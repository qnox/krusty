//! The `cannot infer type for type parameter` report over a selected call's common inference
//! outcome.
//!
//! Every selected callable, a constructor included, records its type arguments in the selected
//! generic-call record; a formal nothing constrained has no recorded solution. The report reads
//! that record together with the callable's result signature at a completion root, after any
//! enclosing call or joined conditional sibling has had the chance to complete it. It never
//! reconstructs inference evidence from the specialized parameters or the completed result type.

use super::*;

impl Checker<'_> {
    /// Type `e` as a statement whose value is discarded.
    pub(super) fn expr_statement(&mut self, scope: &CheckerScope<'_>, e: ExprId) -> Ty {
        self.discarded_exprs.insert(e);
        let ty = self.expr_with_context(scope, e, false);
        // kotlinc checks the last expression of a lambda coerced to `Unit` against `Unit`, so a
        // call whose result is its own open formal infers it (`coerceToUnit { builder {} }`)
        // unless the formal's bound excludes `Unit` (`T : Number` stays uninferred).
        if self.lambda_returns.unit_coerced_tails.contains(&e)
            && self
                .unit_coerced_open_result_bound(e, ty)
                .is_some_and(|bound| self.receiver_is_assignable(Ty::Unit, bound))
        {
            // A safe call's value is `R?`, so the `Unit` its tail is coerced to is `Unit?` there.
            return self.expr_expected(scope, e, self.unit_tail_expectation(e));
        }
        if let Some(unit) = self.check_declared_unit_value(scope, e, e) {
            return unit;
        }
        if !self.joined_branch_values.contains(&e)
            && self.report_unbound_call_result_type_parameter(scope, e)
        {
            Ty::Error
        } else {
            ty
        }
    }

    fn unit_tail_expectation(&self, value: ExprId) -> Ty {
        if matches!(self.file.expr(value), Expr::SafeCall { .. }) {
            Ty::nullable(Ty::Unit)
        } else {
            Ty::Unit
        }
    }

    /// Check `checked` against `Unit` when its value `value` sits in a position whose `Unit` the
    /// lambda's expected type declares and nothing but that expectation fixes the call's result.
    pub(super) fn check_declared_unit_value(
        &mut self,
        scope: &CheckerScope<'_>,
        checked: ExprId,
        value: ExprId,
    ) -> Option<Ty> {
        (self.lambda_returns.declared_unit_values.contains(&value)
            && self.unit_fixes_lambda_only_result(value))
        .then(|| self.expr_expected(scope, checked, self.unit_tail_expectation(value)))
    }

    /// Whether a unit-coerced tail call's result formal can be `Unit`: the call returns the bare
    /// formal, only its lambda arguments constrain it, and its bounds admit `Unit`.
    /// kotlinc adds the lambda's `Unit` to the call before it analyzes those postponed arguments,
    /// so they are checked against `Unit` too. A receiver, a value argument, a written lambda
    /// parameter type or a written type argument that mentions the formal fixes it first.
    fn unit_fixes_lambda_only_result(&self, call: ExprId) -> bool {
        let (Expr::Call { args, .. }
        | Expr::SafeCall {
            args: Some(args), ..
        }) = self.file.expr(call)
        else {
            return false;
        };
        if self
            .file
            .call_type_args
            .get(&call.0)
            .is_some_and(|arguments| !arguments.is_empty())
        {
            return false;
        }
        let Some(signature) = self.selected_result_signature(call) else {
            return false;
        };
        let Some(formal) = signature.ret.ty_param_name() else {
            return false;
        };
        let Some(index) = signature
            .formals
            .iter()
            .position(|candidate| candidate.as_str() == formal)
        else {
            return false;
        };
        let mentions = |ty: Ty| ty_mentions_param(ty, &signature.formals[index..=index]);
        // A lambda that writes its parameter types may state the formal there.
        let states_inputs = args.iter().any(|&argument| {
            self.file
                .lambda_param_types
                .get(&argument.0)
                .is_some_and(|types| types.iter().any(Option::is_some))
        });
        // The parameter each argument was bound to, as the selected call committed it.
        let Some(commitment) = self.resolved_call_arg_slots.get(&call) else {
            return false;
        };
        // Only a lambda literal is analyzed after the call takes `Unit`. A function value, a
        // reference or an anonymous function is typed already and constrains the formal itself.
        let postponed = |index: usize| {
            commitment
                .argument_bindings
                .iter()
                .filter(|binding| binding.parameter == index)
                .all(|binding| {
                    matches!(self.file.expr(binding.argument), Expr::Lambda { .. })
                        && !self.file.anon_fun_lambdas.contains(&binding.argument.0)
                })
        };
        let mut lambda_result = false;
        for (index, &parameter) in signature.params.iter().enumerate() {
            if !mentions(parameter) {
                continue;
            }
            let TyKind::Fun(function) = parameter.kind() else {
                return false;
            };
            let stated_input = states_inputs && function.params.iter().any(|&ty| mentions(ty));
            if stated_input || !postponed(index) {
                return false;
            }
            lambda_result |= mentions(function.ret);
        }
        // A formal bounded by the result formal (`T : S`) is its subtype, so what a receiver or a
        // value argument gives that formal bounds the result from below.
        let mut subtypes = vec![index];
        let mut next = 0;
        while let Some(&supertype) = subtypes.get(next) {
            next += 1;
            let supertype = signature.formals[supertype].as_str();
            for (candidate, bounds) in signature.formal_bounds.iter().enumerate() {
                if !subtypes.contains(&candidate)
                    && bounds
                        .iter()
                        .any(|bound| bound.ty_param_name() == Some(supertype))
                {
                    subtypes.push(candidate);
                }
            }
        }
        let bounded_from_below = subtypes[1..].iter().any(|&subtype| {
            let mentions = |ty: Ty| ty_mentions_param(ty, &signature.formals[subtype..=subtype]);
            signature.receiver.is_some_and(mentions)
                || signature.params.iter().any(|&parameter| {
                    !matches!(parameter.kind(), TyKind::Fun(_)) && mentions(parameter)
                })
        });
        lambda_result
            && !bounded_from_below
            && !signature.receiver.is_some_and(mentions)
            && signature.formal_bounds.get(index).is_none_or(|bounds| {
                bounds
                    .iter()
                    .all(|&bound| self.receiver_is_assignable(Ty::Unit, bound))
            })
    }

    /// The bound of the result formal a unit-coerced tail call leaves open: the formal its type
    /// still is, or the bare result formal one of its lambda arguments returns an unconstrained
    /// producer for (`run { run { m() } }`, whose inner result is the `Nothing` completion of
    /// `m()`'s variable; or `my x@{ if (c) return@x m(); "s" }`, where `Unit` still reaches `m()`
    /// although another value gives the result a type).
    fn unit_coerced_open_result_bound(&self, call: ExprId, ty: Ty) -> Option<Ty> {
        if self.unbound_call_result_signature(call).is_some() {
            return ty.ty_param_bound();
        }
        let (Expr::Call { args, .. }
        | Expr::SafeCall {
            args: Some(args), ..
        }) = self.file.expr(call)
        else {
            return None;
        };
        let signature = self.selected_result_signature(call)?;
        let formal = signature.ret.non_null().ty_param_name()?;
        let index = signature
            .formals
            .iter()
            .position(|candidate| candidate.as_str() == formal)?;
        self.selected_call_type_arguments(call)?
            .get(index)
            .copied()
            .flatten()?;
        self.lambda_values_include_open_producer(args).then(|| {
            signature
                .formal_bounds
                .get(index)
                .and_then(|bounds| bounds.first())
                .copied()
                .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")))
        })
    }

    /// The signature of `call` when its bare result formal was only completed from the
    /// unconstrained producer a lambda argument returns (`run { m() }`, whose result is the
    /// provisional `Nothing` of `m()`'s variable). Its result is as open to a sibling or an
    /// expectation as an unbound call's.
    pub(super) fn lambda_completed_result_signature(
        &self,
        call: ExprId,
    ) -> Option<std::borrow::Cow<'_, GenericSig>> {
        let Expr::Call { args, .. } = self.file.expr(call) else {
            return None;
        };
        if self
            .file
            .call_type_args
            .get(&call.0)
            .is_some_and(|arguments| !arguments.is_empty())
        {
            return None;
        }
        let signature = self.selected_result_signature(call)?;
        let formal = signature.ret.non_null().ty_param_name()?;
        let index = signature
            .formals
            .iter()
            .position(|candidate| candidate.as_str() == formal)?;
        let solution = self
            .selected_call_type_arguments(call)?
            .get(index)
            .copied()
            .flatten()?;
        (self.lambda_result_completes_unconstrained_producer(args, solution)
            && self.lambda_producers_return_bare_formal(args))
        .then_some(signature)
    }

    /// Whether a lambda's unbound terminal call returns its formal itself (`produce()`: `T`), not a
    /// nullable or wrapped form (`valueOfOrNull(it)`: `E?`). A bare result formal takes a sibling
    /// branch's type as its solution; `E?` has no solution of that form, so the join of the
    /// branches is left to the conditional itself.
    fn lambda_producers_return_bare_formal(&self, arguments: &[ExprId]) -> bool {
        self.lambda_terminal_values(arguments)
            .into_iter()
            .any(|call| {
                self.unbound_call_result_signature(call)
                    .is_some_and(|signature| {
                        let ret = signature.ret;
                        !ret.is_nullable() && ret.ty_param_name().is_some()
                    })
            })
    }

    /// Record a source constructor call's inferred declaration-order `bindings`, where a type
    /// parameter nothing bound is still `Ty::Error`. The captured type parameters of an inner or
    /// local classifier follow in normalized classifier order, as the dependency record does; they
    /// come from the enclosing receiver or declaration and are always solved.
    pub(super) fn record_source_constructor_type_arguments(
        &mut self,
        call: ExprId,
        class: &ClassSig,
        bindings: &[Ty],
        captured_bindings: &crate::types::TyParamBindings,
    ) {
        let bound = class
            .type_params
            .iter()
            .map(crate::types::TyParamName::from)
            .zip(bindings.iter().copied())
            .filter(|(_, binding)| *binding != Ty::Error)
            .collect::<crate::symbol_resolver::GSigBinds>();
        let bounds = class
            .type_param_bounds
            .iter()
            .map(|bound| {
                (*bound != Ty::Error)
                    .then_some(*bound)
                    .into_iter()
                    .collect()
            })
            .collect::<Vec<_>>();
        let mut arguments = crate::symbol_resolver::solved_constructor_type_arguments(
            class.internal_name(),
            &class.type_params,
            &bounds,
            &bound,
        );
        let captured = &class.captured_type_parameters;
        arguments.extend(
            captured
                .type_params
                .iter()
                .enumerate()
                .map(|(index, formal)| {
                    // With no applied outer receiver, the captured declaration is the one the
                    // construction site sees lexically, so its argument is that type parameter.
                    Some(
                        captured_bindings
                            .get(formal.as_str())
                            .copied()
                            .unwrap_or_else(|| {
                                let bound = captured
                                    .type_param_bounds
                                    .get(index)
                                    .copied()
                                    .filter(|bound| *bound != Ty::Error)
                                    .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
                                Ty::ty_param(formal, bound)
                            }),
                    )
                }),
        );
        self.replace_call_type_arguments(call, arguments);
    }

    /// Record a dependency constructor call's inferred `bindings`. Only the classifier's own type
    /// parameters are the call's to infer; the captured ones of an inner classifier come from its
    /// outer receiver and are always solved.
    pub(super) fn record_library_constructor_type_arguments(
        &mut self,
        call: ExprId,
        owner: TypeName,
        classifier: &crate::libraries::LibraryType,
        bindings: &crate::symbol_resolver::GSigBinds,
    ) {
        let arguments = Self::library_constructor_type_arguments(owner, classifier, bindings);
        self.replace_call_type_arguments(call, arguments);
    }

    /// Record the captured type arguments a construction bound in its checked `instance`. Captured
    /// parameters follow the classifier's own ones in the normalized layout and come from the
    /// outer receiver or the lexical declaration, never from the call's inference, so the
    /// selected-call record takes them from the same application the result type carries.
    pub(super) fn record_captured_constructor_type_arguments(
        &mut self,
        call: ExprId,
        internal: TypeName,
        instance: Ty,
    ) {
        let Some(own) = self
            .resolved_type_name(internal)
            .map(|classifier| classifier.own_type_parameter_count)
        else {
            return;
        };
        let Some(captured) = instance
            .type_args()
            .get(own..)
            .filter(|captured| !captured.is_empty())
        else {
            return;
        };
        let Some(recorded) = self.selected_call_type_arguments(call) else {
            return;
        };
        if recorded.len() != own && recorded.len() != own + captured.len() {
            return;
        }
        let arguments = recorded[..own]
            .iter()
            .copied()
            .chain(captured.iter().copied().map(Some))
            .collect();
        self.replace_call_type_arguments(call, arguments);
    }

    /// Diagnose the inference outcome of a dependency constructor that access control rejects. The
    /// outcome is source-observable, but a rejected call never enters the selected-call record.
    pub(super) fn report_rejected_constructor_type_arguments(
        &mut self,
        call: ExprId,
        owner: TypeName,
        classifier: &crate::libraries::LibraryType,
        bindings: &crate::symbol_resolver::GSigBinds,
    ) {
        let arguments = Self::library_constructor_type_arguments(owner, classifier, bindings);
        let Some(formal) = classifier
            .type_params()
            .iter()
            .zip(arguments)
            .find_map(|(formal, argument)| argument.is_none().then_some(formal))
        else {
            return;
        };
        self.diags.report_error(
            self.call_callee_name_span(call),
            crate::diagnostic_wording::cannot_infer_parameter_type(
                crate::types::type_parameter_source_name(formal),
            ),
        );
    }

    fn library_constructor_type_arguments(
        owner: TypeName,
        classifier: &crate::libraries::LibraryType,
        bindings: &crate::symbol_resolver::GSigBinds,
    ) -> Vec<Option<Ty>> {
        let own = classifier.own_type_parameter_count;
        let formals = classifier.type_params();
        let bounds = classifier.type_param_bounds();
        let own_formals = formals.get(..own).unwrap_or_default();
        let own_bounds = bounds.get(..own).unwrap_or_default();
        let mut arguments = crate::symbol_resolver::solved_constructor_type_arguments(
            owner,
            own_formals,
            own_bounds,
            bindings,
        );
        let completed = crate::symbol_resolver::completed_constructor_result_arguments(
            owner, formals, bounds, bindings,
        );
        arguments.extend(completed.into_iter().skip(arguments.len()).map(Some));
        arguments
    }

    /// Report the formals `call` leaves open, then those of each generic call it passes as an
    /// argument: kotlinc completes the whole call tree at its root, so a nested call's variable
    /// that no constraint fixed is reported at that nested callee, after the enclosing call's.
    pub(super) fn report_unbound_call_result_type_parameter(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
    ) -> bool {
        let failed_to_apply = self.callee_failed_to_apply(call);
        let result_formals = self.open_call_result_formals(scope, call);
        let reported = self.report_ordered_open_call_formals(
            call,
            result_formals,
            !self.joined_branch_values.contains(&call),
        );
        let nested = !failed_to_apply && self.report_argument_open_formals(scope, call);
        reported || nested
    }

    /// Report both kinds of open formal at the selected call's declaration ordinals.
    pub(super) fn report_ordered_open_call_formals(
        &mut self,
        call: ExprId,
        result_formals: impl IntoIterator<Item = (usize, crate::types::TyParamName)>,
        include_non_result_formals: bool,
    ) -> bool {
        let mut open = if include_non_result_formals {
            self.unbound_non_result_type_parameters(call)
        } else {
            Vec::new()
        };
        open.extend(result_formals);
        open.sort_unstable_by_key(|(index, _)| *index);
        let reported = !open.is_empty();
        for (index, formal) in open {
            self.report_uninferred_call_formal(call, index, formal);
        }
        reported
    }

    /// Find a missing substitution for a formal the selected call's signature cannot
    /// constrain. A formal reachable through a parameter, receiver, result or another formal's
    /// bounds is still owned by the call constraint system.
    fn unbound_non_result_type_parameters(
        &self,
        call: ExprId,
    ) -> Vec<(usize, crate::types::TyParamName)> {
        // The raw member view erases the method formals. No inference variable remains merely
        // because their declared ordinal still accepts a written type argument.
        if matches!(self.resolved_calls.get(&call), Some(ResolvedCall::Member(selected))
            if selected.declaring_receiver.unwrap_or(selected.receiver).non_null().is_raw_application())
        {
            return Vec::new();
        }
        let Some(signature) = self.selected_generic_call_signature(call) else {
            return Vec::new();
        };
        let Some(arguments) = self.selected_call_type_arguments(call) else {
            return Vec::new();
        };
        let actual = self.expr_types[call.0 as usize];
        signature
            .formals
            .iter()
            .zip(arguments)
            .enumerate()
            .filter_map(|(index, (formal, argument))| {
                let mentions_formal = |ty| ty_mentions_param(ty, std::slice::from_ref(formal));
                let signature_types = signature
                    .params
                    .iter()
                    .copied()
                    .chain(signature.receiver)
                    .chain([signature.ret, actual]);
                let other_bounds = signature
                    .formal_bounds
                    .iter()
                    .enumerate()
                    .filter(|(other, _)| *other != index)
                    .flat_map(|(_, bounds)| bounds.iter().copied());
                (argument.is_none() && !signature_types.chain(other_bounds).any(mentions_formal))
                    .then_some((index, *formal))
            })
            .collect()
    }

    /// Report the open formals of an initializer's call, including those an expected type leaves
    /// open (`val s: Set<*> = mutableSetOf()`: a star states only the formal's own bound). A
    /// declared type reports its mismatch first, and the variables a mismatching call leaves open
    /// are that error's to report, so `declared` (the initializer's type and the declared one)
    /// reports only when the initializer fits. The answer is whether an initializer without a
    /// declared type stays uninferred.
    pub(super) fn report_initializer_open_formals(
        &mut self,
        scope: &CheckerScope<'_>,
        init: ExprId,
        declared: Option<(Ty, Ty)>,
    ) -> bool {
        match declared {
            None => self.report_unbound_call_result_type_parameter(scope, init),
            Some((actual, declared)) => {
                if self.receiver_is_assignable(actual, declared) {
                    self.report_unbound_call_result_type_parameter(scope, init);
                }
                false
            }
        }
    }

    /// Whether the callee of `call` carries an error other than an unresolved reference. A call
    /// that resolved but failed to apply (a missing argument, say) completes no inference, so its
    /// arguments' variables are not reported beside the callee's own error. An unresolved callee
    /// completes its arguments on their own, which still report.
    fn callee_failed_to_apply(&self, call: ExprId) -> bool {
        let callee = self.call_callee_name_span(call);
        self.diags.diags.iter().any(|diagnostic| {
            diagnostic.severity == crate::diag::Severity::Error
                && diagnostic.file == self.file_index
                && diagnostic.span.lo >= callee.lo
                && diagnostic.span.hi <= callee.hi
                && diagnostic.name != Some(crate::diag::names::UNRESOLVED_REFERENCE)
        })
    }

    fn report_argument_open_formals(&mut self, scope: &CheckerScope<'_>, call: ExprId) -> bool {
        let arguments = match self.file.expr(call) {
            Expr::Call { args, .. } => args.clone(),
            _ => return false,
        };
        let mut reported = false;
        for argument in arguments {
            if matches!(self.file.expr(argument), Expr::Call { .. }) {
                reported |= self.report_unbound_call_result_type_parameter(scope, argument);
            }
        }
        reported
    }

    fn unit_tail_hides_result_formal(
        &self,
        call: ExprId,
        formal: &crate::types::TyParamName,
        signature: &crate::libraries::GenericSig,
    ) -> bool {
        if !self.lambda_returns.unit_coerced_tails.contains(&call) {
            return false;
        }
        if signature.ret.non_null().ty_param_name() != Some(formal.as_str()) {
            return false;
        }
        let bound = signature
            .formals
            .iter()
            .position(|candidate| candidate == formal)
            .and_then(|index| signature.formal_bounds.get(index))
            .and_then(|bounds| bounds.first())
            .copied()
            .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
        let Expr::Call { args, .. } = self.file.expr(call) else {
            return false;
        };
        args.iter().any(|argument| {
            self.unsatisfiable_open_type(*argument, self.expr_types[argument.0 as usize], bound)
                .is_some()
        })
    }

    fn open_call_result_formals(
        &self,
        scope: &CheckerScope<'_>,
        call: ExprId,
    ) -> Vec<(usize, crate::types::TyParamName)> {
        let Some(signature) = self
            .unbound_call_result_signature(call)
            .map(std::borrow::Cow::into_owned)
        else {
            return Vec::new();
        };
        let actual = self.expr_types[call.0 as usize];
        let resolved = self.selected_call_type_arguments(call);
        let lexical_formals = scope.lexical_tparam_identities();
        // A formal lexically in scope here resolved to the enclosing declaration's own type is a
        // complete solution of this call's fresh variable, not an uninferred occurrence.
        let open_formals = signature
            .formals
            .iter()
            .filter(|formal| !lexical_formals.iter().any(|lexical| lexical == *formal))
            .copied()
            .collect::<Vec<_>>();
        let unbound_value_lambda_formals = self.unbound_value_lambda_call_formals.get(&call);
        let open_lambda_result_formals = self.open_lambda_result_call_formals.get(&call);
        let call_arguments = match self.file.expr(call) {
            Expr::Call { args, .. } => args.as_slice(),
            _ => &[],
        };
        let had_postponed_argument_diagnostic = call_arguments
            .iter()
            .any(|argument| self.postponed_diagnostics.was_captured(*argument));
        let call_span = self.span(call);
        let has_nested_diagnostic = self.diags.diags.iter().any(|diagnostic| {
            diagnostic.severity == crate::diag::Severity::Error
                && diagnostic.file == self.file_index
                && diagnostic.span.lo >= call_span.lo
                && diagnostic.span.hi <= call_span.hi
        }) || self
            .postponed_diagnostics
            .contains_error_in_span(self.file_index, call_span);
        // A parameter constrains a formal only through an argument the call passes to it. An
        // empty `vararg` (`arrayOf()`) or an omitted defaulted parameter supplies no evidence. Any
        // leading context parameters precede the committed value slots.
        let committed = self.resolved_call_arg_slots.get(&call);
        let context_parameters = committed.map_or(0, |committed| {
            signature.params.len().saturating_sub(committed.slots.len())
        });
        // A generic call whose own variable is still open is no evidence either: both stay open
        // together, and kotlinc reports the enclosing formal beside the nested one.
        let parameter_receives_argument = |parameter: usize| {
            committed.is_none_or(|committed| {
                parameter < context_parameters
                    || committed.argument_bindings.iter().any(|binding| {
                        binding.parameter + context_parameters == parameter
                            && self
                                .unbound_call_result_signature(binding.argument)
                                .is_none()
                    })
            })
        };
        // kotlinc reports every formal the call leaves open, in declaration order
        // (`emptyMap()` reports both `K` and `V`).
        signature
            .formals
            .iter()
            .enumerate()
            .filter(|(index, formal)| {
                // A unit-coerced tail whose return type is this formal stays quiet when an
                // argument is an enclosing variable that cannot meet the formal's bound.
                // `buildSet { add("a"); onlyNumber(this) }` reports the mismatch only.
                if self.unit_tail_hides_result_formal(call, formal, &signature) {
                    return false;
                }
                // A recorded argument that is only a lambda result's open nested-call variable
                // (`R := T` of `Mono.empty()`) leaves this formal uninferred along with it.
                let open_dependency = resolved
                    .and_then(|arguments| arguments.get(*index))
                    .copied()
                    .flatten()
                    .is_some_and(|argument| {
                        self.type_argument_depends_on_open_lambda_result(call, argument)
                    });
                (ty_mentions_param(actual, std::slice::from_ref(*formal))
                    || ty_mentions_param(signature.ret, std::slice::from_ref(*formal)))
                    && (unbound_value_lambda_formals
                        .is_some_and(|formals| formals.contains(*formal))
                        || open_dependency
                        || had_postponed_argument_diagnostic
                        || has_nested_diagnostic
                        || !signature
                            .params
                            .iter()
                            .enumerate()
                            .any(|(position, parameter)| {
                                ty_mentions_param(*parameter, std::slice::from_ref(*formal))
                                    && parameter_receives_argument(position)
                            }))
                    && (open_lambda_result_formals
                        .is_some_and(|formals| formals.contains(*formal))
                        || open_dependency
                        || resolved
                            .and_then(|arguments| arguments.get(*index))
                            .copied()
                            .flatten()
                            .is_none_or(|argument| ty_mentions_param(argument, &open_formals)))
                    // A star-projected receiver can leave the selected method result bounded by a
                    // non-lexical classifier parameter. That stable symbolic bound is the captured
                    // result Kotlin chooses; it is neither an uninferred method formal nor a
                    // spelling-based fallback. A caller-owned lexical parameter does not have this
                    // property and still requires ordinary inference evidence.
                    && actual
                        .type_parameter_occurrence_bound(formal)
                        .or_else(|| signature.ret.type_parameter_occurrence_bound(formal))
                        .map(Ty::non_null)
                        .is_none_or(|bound| {
                            !bound.is_captured()
                                && bound.ty_param_name().is_none_or(|bound| {
                                    signature.formals.iter().any(|owned| owned == bound)
                                        || lexical_formals.iter().any(|lexical| lexical == bound)
                                })
                        })
            })
            .map(|(index, formal)| (index, *formal))
            .collect()
    }

    /// Report one open formal of `call`. With written type arguments, only a `_` placeholder
    /// leaves a formal open; kotlinc reports it at that placeholder rather than at the callee.
    fn report_uninferred_call_formal(
        &mut self,
        call: ExprId,
        index: usize,
        formal: crate::types::TyParamName,
    ) {
        let span = self
            .file
            .call_type_args
            .get(&call.0)
            .and_then(|syntax| syntax.arguments.get(index))
            .map_or_else(
                || self.call_callee_name_span(call),
                |argument| argument.span,
            );
        self.report_uninferred_formal_at(span, formal.as_str());
    }
}

impl Checker<'_> {
    /// The open type parameters of the generic calls passed as `arguments`, reported at their
    /// callees. Returns whether any was reported. An ambiguous call reports these instead of the
    /// ambiguity: candidates that differ only where a generic call argument leaves its own type
    /// parameter open are not ambiguous, and kotlinc reports the open parameter.
    pub(super) fn report_open_formals_of_call_arguments(
        &mut self,
        scope: &CheckerScope<'_>,
        arguments: &[ExprId],
    ) -> bool {
        let mut reported = false;
        for &argument in arguments {
            reported |= self.report_unbound_call_result_type_parameter(scope, argument);
        }
        reported
    }

    /// A generic call passed as an argument whose own formal nothing constrains: kotlinc reports
    /// that formal at the nested callee, then the argument against its parameter with the formal
    /// rendered `uninferred T (of fun <T> name)`. Returns whether the argument is reported.
    pub(super) fn report_uninferred_call_argument(
        &mut self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        expected: Ty,
        actual: Ty,
    ) -> bool {
        let Some(ResolvedCall::TopLevel(selected)) = self.resolved_calls.get(&argument) else {
            return false;
        };
        let name = selected.callable.name.clone();
        let Some(signature) = self
            .unbound_call_result_signature(argument)
            .map(std::borrow::Cow::into_owned)
        else {
            return false;
        };
        if !self.report_unbound_call_result_type_parameter(scope, argument) {
            return false;
        }
        if !self.receiver_is_assignable(actual, expected) {
            let owner = Self::uninferred_callable_owner(&name, &signature);
            let owners = self.publish_formal_identity_owners(
                signature
                    .formals
                    .iter()
                    .map(|formal| (formal.as_str(), Some(false))),
                owner,
            );
            self.report_assignability_error(expected, actual, self.span(argument), "argument");
            self.restore_type_parameter_owners(owners);
        }
        true
    }
}

/// Complete a source constructor's declaration-order `bindings`: a `null`-only binding is
/// `Nothing?`, and a type parameter nothing bound takes its declared bound as the call's
/// provisional result (its selected-call record has no solution for it unless it is a self type).
pub(super) fn complete_source_constructor_bindings(
    class: &ClassSig,
    mut bindings: Vec<Ty>,
) -> Vec<Ty> {
    for (index, binding) in bindings.iter_mut().enumerate() {
        if *binding == Ty::Null {
            *binding = Ty::nullable(Ty::Nothing);
        } else if *binding == Ty::Error {
            *binding = class
                .type_param_bounds
                .get(index)
                .copied()
                .filter(|bound| *bound != Ty::Error)
                .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
        }
    }
    bindings
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The selected-call record of every constructor named `callee` in `source`.
    fn constructor_records(source: &str, callee: &str) -> Vec<Option<Vec<Option<Ty>>>> {
        let mut diagnostics = crate::diag::DiagSink::new();
        let (file, _, types) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        assert_eq!(
            diagnostics
                .diags
                .iter()
                .map(|diagnostic| diagnostic.msg.as_str())
                .collect::<Vec<_>>(),
            Vec::<&str>::new()
        );
        let types = types.expect("checked file");
        file.expr_arena
            .iter()
            .enumerate()
            .filter_map(|(raw, expression)| {
                let Expr::Call { callee: target, .. } = expression else {
                    return None;
                };
                matches!(
                    file.expr(*target),
                    Expr::Name(name) | Expr::Member { name, .. } if name == callee
                )
                .then(|| {
                    types
                        .selected_call_type_arguments_for_test(ExprId(raw as u32))
                        .map(<[Option<Ty>]>::to_vec)
                })
            })
            .collect()
    }

    #[test]
    fn an_inner_source_constructor_records_its_captured_argument() {
        let records = constructor_records(
            "class Box<T>(val t: T) { inner class In<U>(val u: U) }\n\
             fun make(box: Box<String>): Any = box.In(1)\n",
            "In",
        );
        assert_eq!(records, vec![Some(vec![Some(Ty::Int), Some(Ty::String)])]);
    }

    #[test]
    fn a_local_source_constructor_records_its_captured_argument() {
        let records = constructor_records(
            "fun <T> make(t: T): Any {\n\
             class Local(val n: Int) { fun get(): T = t }\n\
             return Local(1)\n\
             }\n",
            "Local",
        );
        let [Some(arguments)] = records.as_slice() else {
            panic!("one selected local constructor record: {records:?}")
        };
        let [Some(argument)] = arguments.as_slice() else {
            panic!("the captured `T` must be recorded as the lexical parameter: {arguments:?}")
        };
        let (TyKind::TyParam(name, bound) | TyKind::Var(name, bound)) = argument.kind() else {
            panic!("the captured `T` must be recorded as the lexical parameter: {arguments:?}")
        };
        assert_eq!(crate::types::type_parameter_source_name(&name), "T");
        assert_eq!(bound, Ty::nullable(Ty::obj("kotlin/Any")));
    }

    #[test]
    fn declared_unit_lambda_tail_safe_call_fixes_its_result_to_unit() {
        let source = "\
class Sink { fun add(value: String): Boolean = true }
inline fun <T, R> T.pass(block: (T) -> R): R = block(this)
fun takeUnit(block: () -> Unit) { block() }
fun f(key: String?, xs: Sink) {
    takeUnit {
        key?.pass { xs.add(it) }
    }
}
";
        let mut diagnostics = crate::diag::DiagSink::new();
        let (file, _, types) = crate::frontend::analyze_source_standalone(source, &mut diagnostics);
        assert_eq!(
            diagnostics
                .diags
                .iter()
                .map(|diagnostic| diagnostic.msg.as_str())
                .collect::<Vec<_>>(),
            Vec::<&str>::new()
        );
        let types = types.expect("checked file");
        let safe_calls = file
            .expr_arena
            .iter()
            .enumerate()
            .filter_map(|(raw, expression)| {
                matches!(expression, Expr::SafeCall { name, args: Some(_), .. } if name == "pass")
                    .then(|| types.selected_call_type_arguments_for_test(ExprId(raw as u32)))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            safe_calls,
            vec![Some([Some(Ty::String), Some(Ty::Unit)].as_slice())]
        );
    }
}
