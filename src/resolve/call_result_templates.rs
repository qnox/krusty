//! Generic result templates of checked calls.
//!
//! Expected-type inference asks two questions about an already checked call: which generic result
//! shape an enclosing constraint may still solve (its template), and whether the call's current
//! result is still open. Both are answered from the selection the checker retained, never from the
//! callee spelling.
//!
//! A call made inside its callee's own declaration (`Tree(label)` inside `class Tree<T>`, or a
//! recursive `f(x)` inside `fun <T> f`) sees the callee's formals as ordinary lexical types, while
//! the call itself infers fresh variables for them
//! ([`crate::symbol_resolver::CallSiteVariables`]). Selection solves with the scope in hand; these
//! later queries have only the expression, so the call's lexical formals are recorded when it is
//! checked, and a template renames them to the call's fresh variables exactly as solving did.

use super::*;
use crate::types::TyKind;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SelectedGenericDeclaration {
    Source(crate::fir::DeclarationId),
    External(crate::fir::ExternalCallableId),
    Local(StmtId),
}

fn selected_declaration(
    source: Option<crate::fir::DeclarationId>,
    external: Option<crate::fir::ExternalCallableId>,
) -> Option<SelectedGenericDeclaration> {
    match (source, external) {
        (Some(declaration), _) => Some(SelectedGenericDeclaration::Source(declaration)),
        (None, Some(declaration)) => Some(SelectedGenericDeclaration::External(declaration)),
        (None, None) => None,
    }
}

/// The declaration and generic call shape selected for one checked expression. A contextual
/// completion is reapplied only when both snapshots carry the same stable semantic identity; an
/// identity-less synthesized declaration is left exactly as its recheck committed it.
pub(super) struct SelectedGenericCallShape {
    declaration: Option<SelectedGenericDeclaration>,
    signature: GenericSig,
}

impl SelectedGenericCallShape {
    pub(super) fn can_reapply_completion_to(&self, other: &Self) -> bool {
        match (self.declaration, other.declaration) {
            (Some(left), Some(right)) => left == right && self.signature == other.signature,
            (Some(_), None) | (None, Some(_)) | (None, None) => false,
        }
    }

    pub(super) fn signature(&self) -> &GenericSig {
        &self.signature
    }

    #[cfg(test)]
    pub(super) fn source_for_test(
        declaration: u32,
        signature: GenericSig,
    ) -> SelectedGenericCallShape {
        SelectedGenericCallShape {
            declaration: Some(SelectedGenericDeclaration::Source(
                crate::fir::DeclarationId::from_raw(declaration),
            )),
            signature,
        }
    }
}

impl Checker<'_> {
    /// Whether a selected call can infer its result from `expected` after expression-owned result
    /// transformations have been preserved. The declaration supplies the generic result shape, but
    /// a safe call adds nullability outside that shape and contextual inference cannot erase it.
    pub(super) fn call_result_can_bind_expected(&self, expression: ExprId, expected: Ty) -> bool {
        // `Any`/`Any?` cannot bind anything: every result is already a subtype, so the
        // expectation carries no constraint for a result variable. A literal declared
        // `Map<String, Any?>` hands `Any?` to every nested value and used to re-enter each level
        // once more for it (see `selected_argument_type` for the equal-type case).
        if expected
            .non_null()
            .obj_internal()
            .is_some_and(|owner| owner == crate::types::wk::any())
        {
            return false;
        }
        if let Expr::Elvis { lhs, rhs } = self.file.expr(expression) {
            // An Elvis carries the selected generic-result decision of either branch. Treating only
            // a syntactic CALL as contextual made `null ?: emptyList()` opaque to an enclosing
            // `Collection<Int>` parameter even though the RHS had already selected `emptyList<T>`.
            return self.call_result_can_bind_expected(*lhs, Ty::nullable(expected))
                || self.call_result_can_bind_expected(*rhs, expected);
        }
        if matches!(
            self.file.expr(expression),
            Expr::If {
                else_branch: Some(_),
                ..
            } | Expr::When { .. }
        ) {
            // A conditional completes as one call whose branches are its lower bounds, so the
            // expectation reaches every terminal value (`s.ret(if (c) KL() else KL())` against
            // `KL<String>`). A conditional that is no value of its own, like a `when` without an
            // `else`, is its own terminal and binds nothing here.
            let mut values = Vec::new();
            super::conditional_branch::terminal_value_expressions(
                self.file,
                expression,
                &|_| false,
                &mut values,
            );
            return values.into_iter().any(|value| {
                value != expression && self.call_result_can_bind_expected(value, expected)
            });
        }
        if let Expr::SafeCall { receiver, .. } = self.file.expr(expression) {
            let receiver = self.expr_types[receiver.0 as usize];
            if receiver.is_reference() && !expected.admits_null() {
                return false;
            }
        }
        if self
            .file
            .call_type_args
            .get(&expression.0)
            .is_some_and(|arguments| !arguments.is_empty())
        {
            return false;
        }
        if matches!(
            self.expr_lowers.get(&expression),
            Some(ExprLowering::CompilerSynthetic(
                crate::synthetics::SyntheticKind::ReferenceVararg
            ))
        ) {
            let expected = expected.non_null();
            let actual = self.expr_types[expression.0 as usize].non_null();
            return expected.is_reference_array()
                && expected.array_elem().is_some()
                && actual.is_reference_array();
        }
        if self.call_result_reapplies_its_classifier(expression, expected) {
            return true;
        }
        let resolved = self.resolved_calls.get(&expression);
        let generic = self.expected_type_callable_signature(expression);
        crate::trace_compiler!(
            "expected_call",
            "argument expression={expression:?} expected={expected:?} selected={} generic_ret={:?}",
            resolved.is_some(),
            generic.as_ref().map(|signature| signature.ret),
        );
        let Some(generic) = generic else {
            return false;
        };
        let source = self.fed_source();
        let provisional = self.provisional_result(
            expression,
            self.recorded_result_evidence(expression, &generic),
        );
        crate::symbol_resolver::infer_generic_return_bindings_from_symbols(
            &source,
            &generic,
            expected,
            |actual, bound| self.receiver_is_assignable(actual, bound),
        )
        .is_some_and(|bindings| {
            crate::symbol_resolver::expected_result_keeps_call_evidence(
                provisional,
                &generic,
                expected,
                &bindings,
                |actual, bound| self.receiver_is_assignable(actual, bound),
            )
        })
    }

    /// Whether the call `expression` produces the generic classifier `expected` applies, so the
    /// expected type only re-solves the call's own type arguments (`Holder(1)` as `Holder<Any>`):
    /// the argument fits that parameter as any assignable one does.
    pub(super) fn call_result_reapplies_its_classifier(
        &self,
        expression: ExprId,
        expected: Ty,
    ) -> bool {
        if !matches!(self.file.expr(expression), Expr::Call { .. }) {
            return false;
        }
        let actual = self.expr_types[expression.0 as usize];
        let expected_owner = expected.kotlin_class_internal();
        // A nullable result keeps its nullability under every binding of its arguments.
        expected_owner.is_some()
            && (!actual.is_nullable() || expected.admits_null())
            && expected_owner == actual.kotlin_class_internal()
            && expected_owner
                .and_then(|owner| self.resolver().classifier(owner))
                .is_some_and(|class| !class.type_params.is_empty())
    }

    /// The argument kind of the nested generic call `argument`, whose checked type is `ty`.
    pub(super) fn expected_type_callable_argument(
        &self,
        argument: ExprId,
        ty: Ty,
        signature: GenericSig,
    ) -> CallArgKind {
        CallArgKind::ExpectedTypeCallable {
            provisional: ty,
            generic_sig: std::sync::Arc::new(signature),
            provisional_open: self.provisional_result(argument, ty).open,
        }
    }

    /// `ty`, the expectation-free result of the nested call `expression`, with whether it still
    /// names an open formal. A type parameter lexically in scope at that call is the enclosing
    /// declaration's own type (`R` in `Box(listOf(r))` inside `fun <R>`), as fixed as a classifier.
    pub(super) fn provisional_result(
        &self,
        expression: ExprId,
        ty: Ty,
    ) -> crate::symbol_resolver::ProvisionalResult {
        crate::symbol_resolver::ProvisionalResult {
            ty,
            open: ty
                .mentions_open_ty_param(&|formal| self.lexically_fixed_at_call(expression, formal)),
        }
    }

    /// The nested call's result as evidence from its own inputs. A result formal its selection
    /// recorded without a solution is still open: the checked type's default completion for it
    /// (`Completion<Any?>` for `Completion {}`, whose lambda takes `T` from context) is not a
    /// lower bound an enclosing expectation must keep.
    fn recorded_result_evidence(&self, expression: ExprId, generic: &GenericSig) -> Ty {
        let provisional = self.expr_types[expression.0 as usize];
        let Some(recorded) = self.selected_call_type_arguments(expression) else {
            return provisional;
        };
        if recorded.len() != generic.formals.len() || recorded.iter().all(Option::is_some) {
            return provisional;
        }
        let solved = generic
            .formals
            .iter()
            .zip(recorded)
            .filter_map(|(formal, argument)| argument.map(|argument| (*formal, argument)))
            .collect::<crate::symbol_resolver::GSigBinds>();
        crate::symbol_resolver::ty_subst_keep_unbound(generic.ret, &solved)
    }

    /// Whether this nested call has no input-fixed result shape and therefore receives an ordinary
    /// successful-argument score until the enclosing declarations' parameter shapes are compared.
    pub(super) fn argument_uses_context_only_result(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
    ) -> bool {
        let argument = self.call_arg_kind(scope, argument);
        argument.is_expected_type_callable() && !argument.result_is_input_constrained()
    }

    /// Whether the result classifier of the context-only nested call `argument` is related to the
    /// classifier `expected` names. A result whose class is neither `expected`'s nor one of its
    /// subtypes cannot be reshaped into it by any binding of the call's type arguments.
    pub(super) fn context_only_result_reaches(&self, argument: ExprId, expected: Ty) -> bool {
        let Some(generic) = self.expected_type_callable_signature(argument) else {
            return true;
        };
        crate::symbol_resolver::result_classifier_reaches(&self.fed_source(), generic.ret, expected)
    }

    /// Whether the context-only nested call `argument` fits `expected` only as an intersection
    /// that no value can have, or only possibly (`<T : Number> make(): T` for a `Boolean`). Such a
    /// candidate applies when it is alone and yields to any overload that needs no such solution.
    pub(super) fn context_only_result_infers_empty_intersection(
        &self,
        argument: ExprId,
        expected: Ty,
    ) -> bool {
        let Some(generic) = self.expected_type_callable_signature(argument) else {
            return false;
        };
        crate::symbol_resolver::result_infers_empty_intersection(
            &self.fed_source(),
            &generic,
            expected,
        )
    }

    /// Whether the selected nested call took a solution for every one of its type arguments from
    /// inputs that are themselves determined. A formal no input reaches (`T` of `produce()`) is
    /// only completed, whatever its recorded completion. An argument that is another call whose
    /// result is still open (`forward(produce())`) only passes on a provisional completion. An
    /// argument of integer literal type is not determined either: its provisional `Int` widens to
    /// the type the enclosing parameter expects (`listOf(-1)` as `List<Long>`).
    pub(super) fn nested_call_type_arguments_solved(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) -> bool {
        self.expected_type_callable_signature(expression)
            .is_some_and(|signature| self.solved_from_inputs(scope, expression, &signature))
    }

    fn solved_from_inputs(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        signature: &GenericSig,
    ) -> bool {
        let Some(committed) = self.resolved_call_arg_slots.get(&expression) else {
            return false;
        };
        let Some(recorded) = self.selected_call_type_arguments(expression) else {
            return false;
        };
        // Any leading context parameters precede the committed value slots.
        let context_parameters = signature.params.len().saturating_sub(committed.slots.len());
        let reaches = |formal: &crate::types::TyParamName, ty: Ty| {
            ty_mentions_param(ty, std::slice::from_ref(formal))
        };
        let named_by_input = |formal: &crate::types::TyParamName| {
            signature
                .receiver
                .is_some_and(|receiver| reaches(formal, receiver))
                || signature.params[..context_parameters]
                    .iter()
                    .any(|&parameter| reaches(formal, parameter))
                || committed.argument_bindings.iter().any(|binding| {
                    signature
                        .params
                        .get(binding.parameter + context_parameters)
                        .is_some_and(|&parameter| reaches(formal, parameter))
                })
        };
        let reached_by_input = |formal: &crate::types::TyParamName| {
            crate::symbol_resolver::reached_through_bounds(signature, formal, named_by_input)
        };
        !recorded.is_empty()
            && recorded.iter().all(Option::is_some)
            && signature.formals.iter().all(reached_by_input)
            && committed
                .argument_bindings
                .iter()
                .all(|binding| self.argument_type_is_determined(scope, binding.argument))
    }

    /// Whether a nested call's argument contributes a fixed type to that call's inputs. A generic
    /// call whose result is its own template is determined only when its own inputs solved it.
    fn argument_type_is_determined(&self, scope: &CheckerScope<'_>, argument: ExprId) -> bool {
        if matches!(
            self.call_arg_kind(scope, argument),
            CallArgKind::IntegerLiteral { .. }
        ) || self.unbound_call_result_signature(argument).is_some()
        {
            return false;
        }
        self.expected_type_callable_signature(argument)
            .is_none_or(|signature| self.solved_from_inputs(scope, argument, &signature))
    }

    /// Whether an enclosing parameter may complete this nested result without replacing type
    /// evidence fixed by the nested call's own inputs.
    pub(super) fn argument_result_may_bind_expected(
        &self,
        scope: &CheckerScope<'_>,
        argument: ExprId,
        expected: Ty,
    ) -> bool {
        let kind = self.call_arg_kind(scope, argument);
        (kind.may_bind_result_during_overload_selection(expected)
            || self.input_evidence_fits_expected_result(&kind, argument, expected))
            && self.call_result_can_bind_expected(argument, expected)
    }

    /// Whether the type arguments a nested generic call takes from its own inputs stay below the
    /// ones `expected` gives its result. Inputs are lower bounds of the call's variables, so
    /// `arrayOf("OK")` completes to an expected `Array<Any>` while `listOf(1, 2)` cannot
    /// complete to `Collection<String>`, nor `listOf(x as Any)` to `List<String>`.
    fn input_evidence_fits_expected_result(
        &self,
        kind: &crate::symbol_resolver::CallArgKind,
        expression: ExprId,
        expected: Ty,
    ) -> bool {
        let crate::symbol_resolver::CallArgKind::ExpectedTypeCallable {
            provisional,
            generic_sig,
            ..
        } = kind
        else {
            return false;
        };
        let source = self.fed_source();
        let Some(expected_bindings) =
            crate::symbol_resolver::infer_generic_return_bindings_from_symbols(
                &source,
                generic_sig,
                expected,
                |actual, bound| self.receiver_is_assignable(actual, bound),
            )
        else {
            return false;
        };
        // The provisional result carries the input evidence; read it through the same
        // result-binding path as the expectation so both sides bind the same formals.
        let input_bindings = crate::symbol_resolver::infer_generic_return_bindings_from_symbols(
            &source,
            generic_sig,
            *provisional,
            |actual, bound| self.receiver_is_assignable(actual, bound),
        )
        .unwrap_or_default();
        // A formal the nested selection recorded without a solution is still open: the
        // provisional result's default completion for it is not a lower bound the expectation
        // must keep. A solved formal keeps its solution as evidence, `Any` included.
        let recorded = self
            .selected_call_type_arguments(expression)
            .filter(|recorded| recorded.len() == generic_sig.formals.len());
        let postponed = self.postponed_argument_formals(expression, generic_sig);
        generic_sig
            .formals
            .iter()
            .enumerate()
            .all(|(index, formal)| {
                let unsolved = recorded.is_some_and(|recorded| recorded[index].is_none());
                if unsolved || postponed.contains(formal) {
                    return true;
                }
                match (input_bindings.get(formal), expected_bindings.get(formal)) {
                    (Some(&input), Some(&expected)) => self.receiver_is_assignable(input, expected),
                    _ => true,
                }
            })
    }

    /// The formals of a nested call that only its postponed arguments (lambdas and callable
    /// references) reach: such an argument's provisional shape (`() -> Unit` for `{}`) is not
    /// evidence an enclosing expectation (`Sh.() -> Unit`) must keep. A formal the receiver, a
    /// context parameter or an ordinary argument also reaches (`T` of `Node().apply { }`) keeps
    /// that evidence. Arguments reach parameters through the selected call's committed mapping,
    /// so named, vararg and trailing-lambda arguments land on the parameter they were passed to.
    fn postponed_argument_formals(
        &self,
        expression: ExprId,
        generic_sig: &GenericSig,
    ) -> Vec<crate::types::TyParamName> {
        let Some(committed) = self.resolved_call_arg_slots.get(&expression) else {
            return Vec::new();
        };
        // Any leading context parameters precede the committed value slots.
        let context_parameters = generic_sig
            .params
            .len()
            .saturating_sub(committed.slots.len());
        let reaches = |formal: &crate::types::TyParamName, ty: Ty| {
            ty_mentions_param(ty, std::slice::from_ref(formal))
        };
        generic_sig
            .formals
            .iter()
            .filter(|formal| {
                let through = |postponed: bool| {
                    committed.argument_bindings.iter().any(|binding| {
                        self.file.is_callable_syntax(binding.argument) == postponed
                            && generic_sig
                                .params
                                .get(binding.parameter + context_parameters)
                                .is_some_and(|&parameter| reaches(formal, parameter))
                    })
                };
                through(true)
                    && !through(false)
                    && !generic_sig.params[..context_parameters]
                        .iter()
                        .any(|&parameter| reaches(formal, parameter))
                    && !generic_sig
                        .receiver
                        .is_some_and(|receiver| reaches(formal, receiver))
            })
            .cloned()
            .collect()
    }

    /// Record the type-parameter identities lexically in scope at `call`.
    pub(super) fn record_call_site_lexical_formals(
        &mut self,
        scope: &CheckerScope<'_>,
        call: ExprId,
    ) {
        let lexical = scope.lexical_tparam_identities();
        if lexical.is_empty() {
            self.call_site_lexical_formals.remove(&call);
        } else {
            self.call_site_lexical_formals.insert(call, lexical);
        }
    }

    /// Whether callee formal `formal` is lexically in scope at `call`, and therefore names the
    /// enclosing declaration's fixed type in that call's checked types.
    fn lexically_fixed_at_call(&self, call: ExprId, formal: &str) -> bool {
        self.call_site_lexical_formals
            .get(&call)
            .is_some_and(|lexical| lexical.iter().any(|identity| identity == formal))
    }

    /// The call expression that owns the inference variables solved at `call`.
    pub(super) fn call_site(&self, call: ExprId) -> crate::types::CallSiteIdentity {
        crate::types::CallSiteIdentity {
            compilation: self.compilation_id,
            file: self.file_index,
            call: call.0,
        }
    }

    /// `signature` as the template of the one call `call`: every formal is that call's variable,
    /// exactly as its constraints were solved.
    fn call_site_signature(&self, call: ExprId, signature: GenericSig) -> GenericSig {
        crate::symbol_resolver::CallSiteVariables::instantiate(&signature, self.call_site(call))
            .signature()
            .clone()
    }

    /// The semantic generic signature retained by one checker-selected call. Declaration origin and
    /// call spelling do not affect expected-result inference.
    pub(super) fn selected_generic_call_signature(
        &self,
        expression: ExprId,
    ) -> Option<&GenericSig> {
        // A `value(args)` call keeps its selected operator on the invoke handoff.
        let target = match self.resolved_calls.get(&expression) {
            Some(target) => target,
            None => match self.expr_lowers.get(&expression)? {
                ExprLowering::Invoke {
                    kind: InvokeKind::Operator { target, .. },
                    ..
                } => target,
                _ => return None,
            },
        };
        match target {
            ResolvedCall::Member(member) => member.member.generic_sig.as_ref(),
            ResolvedCall::TopLevel(call) => call.callable.generic_sig.as_deref(),
            ResolvedCall::Companion(member) => member.generic_sig.as_ref(),
            ResolvedCall::Extension(call) => call.callable.generic_sig.as_deref(),
            ResolvedCall::LocalFunction(call) => call.sig.generic_sig.as_ref(),
            ResolvedCall::MemberExtension { .. } => None,
        }
    }

    /// Declaration-owned generic and source-call shapes of the currently selected winner. Expected
    /// type rechecks use this paired snapshot to replace their commitment atomically; neither half
    /// may be retained from the provisional winner.
    pub(super) fn selected_generic_call_shape(
        &self,
        expression: ExprId,
    ) -> Option<SelectedGenericCallShape> {
        match self.resolved_calls.get(&expression)? {
            ResolvedCall::Member(member) => Some(SelectedGenericCallShape {
                declaration: selected_declaration(
                    member.member.stable_declaration,
                    member.member.external_identity,
                ),
                signature: member.member.generic_sig.clone()?,
            }),
            ResolvedCall::TopLevel(call) => Some(SelectedGenericCallShape {
                declaration: selected_declaration(
                    call.stable_declaration,
                    call.callable.external_identity,
                ),
                signature: call.callable.generic_sig.as_deref()?.clone(),
            }),
            ResolvedCall::Companion(member) => Some(SelectedGenericCallShape {
                declaration: selected_declaration(
                    member.stable_declaration,
                    member.external_identity,
                ),
                signature: member.generic_sig.clone()?,
            }),
            ResolvedCall::Extension(call) => Some(SelectedGenericCallShape {
                declaration: selected_declaration(
                    call.stable_declaration,
                    call.callable.external_identity,
                ),
                signature: call.callable.generic_sig.as_deref()?.clone(),
            }),
            ResolvedCall::LocalFunction(call) => Some(SelectedGenericCallShape {
                declaration: Some(SelectedGenericDeclaration::Local(call.stmt_id)),
                signature: call.sig.generic_sig.clone()?,
            }),
            ResolvedCall::MemberExtension { .. } => None,
        }
    }

    /// Generic result shape that an enclosing selected parameter may constrain. A call whose own
    /// arguments produced a concrete probe is still contextual (`Item(0)` can become `Item<Any>`
    /// when consumed by an invariant outer result), so this is intentionally broader than
    /// [`Self::unbound_call_result_signature`]. Constructor targets carry their stable selected
    /// identity separately from ordinary calls; rebuild only the classifier-owned result template
    /// from the normalized class model, without looking at the callee spelling.
    pub(super) fn expected_type_callable_signature(
        &self,
        expression: ExprId,
    ) -> Option<GenericSig> {
        if self
            .file
            .call_type_args
            .get(&expression.0)
            .is_some_and(|arguments| !arguments.is_empty())
        {
            return None;
        }
        if let Some(signature) = self.contextual_constructor_signatures.get(&expression) {
            return Some(signature.clone());
        }
        // The template is this call's own result shape. A formal that is lexically in scope at
        // the call names the enclosing declaration's fixed type in the checked result, so the
        // template carries the call's fresh variable for it, as constraint solving did.
        self.selected_result_signature(expression)
            .filter(|signature| ty_mentions_param(signature.ret, &signature.formals))
            .map(|signature| self.call_site_signature(expression, signature.into_owned()))
    }

    /// The generic result signature of the callable selected at `expression`. A constructor is an
    /// ordinary callable whose result is its classifier applied to the classifier's formals; the
    /// template is rebuilt from the normalized class model, never from the callee spelling.
    pub(super) fn selected_result_signature(
        &self,
        expression: ExprId,
    ) -> Option<std::borrow::Cow<'_, GenericSig>> {
        let Some(constructor) = self.resolved_constructors.get(&expression) else {
            return self
                .selected_generic_call_signature(expression)
                .map(std::borrow::Cow::Borrowed);
        };
        let owner = constructor.owner();
        let classifier = self.resolved_type_name(owner)?;
        let arguments = classifier
            .type_params()
            .iter()
            .enumerate()
            .map(|(index, formal)| {
                let bound = classifier
                    .type_param_bounds()
                    .get(index)
                    .and_then(|bounds| bounds.first())
                    .copied()
                    .unwrap_or_else(|| Ty::nullable(Ty::obj("kotlin/Any")));
                Ty::ty_param(formal, bound)
            })
            .collect::<Vec<_>>();
        Some(std::borrow::Cow::Owned(GenericSig {
            formals: crate::types::TyParamName::all(classifier.type_params()),
            formal_bounds: classifier.type_param_bounds().clone(),
            receiver: None,
            params: constructor_parameter_shapes(constructor).to_vec(),
            ret: Ty::obj_args_name(owner, &arguments),
            return_policy: GenericReturnPolicy::Exact,
        }))
    }

    /// Whether `argument` is a conditional with a call among its terminal values. kotlinc
    /// completes a conditional as one call, so an expectation-free pre-check of the argument would
    /// complete those branches too early and report them (`s.put(if (c) Box() else Box())` against
    /// `Box<String>`). The selection of a call is not recorded before it is checked, so the shape
    /// is read from the syntax.
    pub(super) fn conditional_has_call_value(&self, argument: ExprId) -> bool {
        if !matches!(
            self.file.expr(argument),
            Expr::If {
                else_branch: Some(_),
                ..
            } | Expr::When { .. }
        ) {
            return false;
        }
        let mut values = Vec::new();
        super::conditional_branch::terminal_value_expressions(
            self.file,
            argument,
            &|_| false,
            &mut values,
        );
        values
            .into_iter()
            .any(|value| value != argument && matches!(self.file.expr(value), Expr::Call { .. }))
    }

    /// Whether `argument` leaves a call result open until its parameter is selected: a generic
    /// call with an unbound result formal, or a conditional with a call among its values.
    pub(super) fn argument_result_is_open(&self, argument: ExprId) -> bool {
        self.unbound_call_result_signature(argument).is_some()
            || self.conditional_has_call_value(argument)
    }

    /// A selected call whose generic result still contains declaration-owned variables. Expected-type
    /// inference consumes this retained declaration; it never repeats lookup from the callee syntax.
    pub(super) fn unbound_call_result_signature(
        &self,
        expression: ExprId,
    ) -> Option<std::borrow::Cow<'_, GenericSig>> {
        // Written type arguments fix every formal, except that a `_` placeholder (`P<String, _>`)
        // leaves its formal to inference: the selected record then has no solution for it.
        if self
            .file
            .call_type_args
            .get(&expression.0)
            .is_some_and(|arguments| !arguments.is_empty())
            && self
                .selected_call_type_arguments(expression)
                .is_none_or(|arguments| arguments.iter().all(Option::is_some))
        {
            return None;
        }
        let selected = self.selected_result_signature(expression);
        crate::trace_compiler!(
            "expected_call",
            "unbound call expression={expression:?} actual={:?} signature={:?} bounds={:?} resolved={:?}",
            self.expr_types[expression.0 as usize],
            selected
                .as_ref()
                .map(|signature| (&signature.formals, signature.ret)),
            selected.as_ref().map(|signature| &signature.formal_bounds),
            self.selected_call_type_arguments(expression),
        );
        let signature =
            selected.filter(|signature| ty_mentions_param(signature.ret, &signature.formals))?;
        let actual = self.expr_types[expression.0 as usize];
        // A formal lexically in scope at this call (a recursive `f(x)` inside `fun <T> f`) is the
        // enclosing declaration's fixed type wherever it occurs in the checked result.
        let open_formals = signature
            .formals
            .iter()
            .filter(|formal| !self.lexically_fixed_at_call(expression, formal))
            .cloned()
            .collect::<Vec<_>>();
        let unresolved_lambda_result = self
            .open_lambda_result_call_formals
            .get(&expression)
            .is_some_and(|unbound| {
                unbound
                    .iter()
                    .any(|formal| ty_mentions_param(signature.ret, std::slice::from_ref(formal)))
            });
        let resolved = self.selected_call_type_arguments(expression);
        // A recorded argument that is only a lambda result's open nested-call variable
        // (`R := T` of `Mono.empty()`) is a dependency, not completion evidence.
        let open_lambda_dependency = resolved.is_some_and(|resolved| {
            resolved.iter().flatten().any(|argument| {
                self.type_argument_depends_on_open_lambda_result(expression, *argument)
            })
        });
        // A result formal the selected call recorded without a solution is open even when the
        // checked result substituted a provisional completion for it (`D(1)` typed `D<Any?>`).
        let recorded_unsolved = resolved.is_some_and(|resolved| {
            signature
                .formals
                .iter()
                .enumerate()
                .filter(|(_, formal)| {
                    ty_mentions_param(signature.ret, std::slice::from_ref(*formal))
                })
                .any(|(index, _)| resolved.get(index).is_some_and(Option::is_none))
        });
        if resolved.is_some_and(|resolved| {
            signature
                .formals
                .iter()
                .enumerate()
                .filter(|(_, formal)| ty_mentions_param(signature.ret, std::slice::from_ref(*formal)))
                .all(|(index, _)| resolved.get(index).is_some_and(Option::is_some))
        }) && !unresolved_lambda_result
            && !open_lambda_dependency
            // Rechecking may have replaced a formerly contextual call with an expectation-free
            // probe. A retained type-argument record is not proof of completion when the current
            // semantic result again contains this callee's declaration variables; the enclosing
            // constraint round must be allowed to solve that live result.
            && !ty_mentions_param(actual, &open_formals)
        {
            return None;
        }
        let provisional = crate::symbol_resolver::ty_subst(
            signature.ret,
            &crate::symbol_resolver::GSigBinds::default(),
        );
        (matches!(actual, Ty::Error)
            || ty_mentions_param(actual, &open_formals)
            || unresolved_lambda_result
            || open_lambda_dependency
            || recorded_unsolved
            || actual == provisional)
            .then_some(signature)
    }

    /// Whether a selected generic producer still needs an enclosing expectation to complete a
    /// type variable carried by a lambda input/receiver.
    ///
    /// For `build { set(Target()) }: Buildee<P>`, the lambda establishes only the lower constraint
    /// `Target <: P`. If the call is itself the invariant argument of `Box<T : Any>(Buildee<T>)`,
    /// freezing the provisional `P = Target` before the enclosing constructor runs loses the valid
    /// completion `T = P = Any`. The selected signature and selected lambda slot are the semantic
    /// evidence; declaration names and constructor spellings do not participate.
    pub(super) fn call_result_has_postponed_input_formal(&self, expression: ExprId) -> bool {
        let Some(signature) = self.selected_generic_call_signature(expression) else {
            return false;
        };
        // A formal the receiver type applies (`Iterable<T>.filter { }`) is bound by the receiver
        // before any lambda runs, so no enclosing expectation is needed to complete it.
        let result_formals = signature
            .formals
            .iter()
            .filter(|formal| ty_mentions_param(signature.ret, std::slice::from_ref(*formal)))
            .filter(|formal| {
                !signature.receiver.is_some_and(|receiver| {
                    ty_mentions_param(receiver, std::slice::from_ref(*formal))
                })
            })
            .collect::<Vec<_>>();
        if result_formals.is_empty() {
            return false;
        }
        let Expr::Call { args, .. } = self.file.expr(expression) else {
            return false;
        };
        if !args
            .iter()
            .any(|argument| matches!(self.file.expr(*argument), Expr::Lambda { .. }))
        {
            return false;
        }
        signature.params.iter().any(|parameter| {
            let TyKind::Fun(function) = parameter.non_null().kind() else {
                return false;
            };
            function.params.iter().any(|input| {
                result_formals
                    .iter()
                    .any(|formal| ty_mentions_param(*input, std::slice::from_ref(*formal)))
            })
        })
    }

    /// A selected generic producer whose provisional result is only its declaration fallback.
    ///
    /// Ordinary calls retain their selected [`GenericSig`] directly. Constructors retain a stable
    /// constructor target instead, so rebuild their classifier-owned result template through
    /// [`Self::expected_type_callable_signature`]. When the checked probe is exactly that template's
    /// fallback substitution (`TypeToken<Any?>` for `TypeToken<T>`), it is not real argument
    /// evidence: an enclosing selected parameter may still complete `T`. Keeping that probe out of
    /// the outer call's first constraint round lets independent sibling arguments bind the outer
    /// formal before the constructor is rechecked against its exact parameter type.
    pub(super) fn unbound_contextual_result_signature(
        &self,
        expression: ExprId,
    ) -> Option<GenericSig> {
        if let Some(signature) = self.unbound_call_result_signature(expression) {
            return Some(signature.into_owned());
        }
        if !self.resolved_constructors.contains_key(&expression) {
            return None;
        }
        let signature = self.expected_type_callable_signature(expression)?;
        let actual = self.expr_types[expression.0 as usize];
        // Selected constructor parameters are declaration-owned shapes. A lexically fixed formal
        // is renamed in the result template, but still marks this call's input evidence.
        let declared_formals = self
            .resolved_constructors
            .get(&expression)
            .and_then(|constructor| self.resolved_type_name(constructor.owner()))
            .map(|classifier| crate::types::TyParamName::all(classifier.type_params()))
            .unwrap_or_default();
        let shape_mentions_result_formal = |shape: Ty| {
            signature
                .formals
                .iter()
                .chain(&declared_formals)
                .any(|formal| ty_mentions_param(shape, std::slice::from_ref(formal)))
        };
        let has_input_evidence = match self.resolved_constructors.get(&expression)? {
            ResolvedConstructor::Source {
                params,
                argument_slots,
                ..
            } => argument_slots.iter().any(|&slot| {
                params
                    .get(slot)
                    .copied()
                    .is_some_and(shape_mentions_result_formal)
            }),
            ResolvedConstructor::Plain { member, args, .. } => {
                member.generic_sig.as_ref().is_some_and(|generic| {
                    generic
                        .params
                        .iter()
                        .take(args.len())
                        .copied()
                        .any(shape_mentions_result_formal)
                })
            }
            ResolvedConstructor::PlainSlots {
                member,
                argument_slots,
                ..
            } => member.generic_sig.as_ref().is_some_and(|generic| {
                argument_slots.iter().any(|&slot| {
                    generic
                        .params
                        .get(slot)
                        .copied()
                        .is_some_and(shape_mentions_result_formal)
                })
            }),
            ResolvedConstructor::Synthetic {
                ctor,
                argument_slots,
                ..
            } => ctor
                .declaration
                .generic_sig
                .as_ref()
                .is_some_and(|generic| {
                    argument_slots.iter().any(|&slot| {
                        generic
                            .params
                            .get(slot)
                            .copied()
                            .is_some_and(shape_mentions_result_formal)
                    })
                }),
        };
        fn is_declaration_fallback(
            symbolic: Ty,
            actual: Ty,
            formals: &[crate::types::TyParamName],
        ) -> bool {
            match (symbolic.kind(), actual.kind()) {
                (TyKind::TyParam(formal, bound) | TyKind::Var(formal, bound), _)
                    if formals.contains(&formal) =>
                {
                    // An alias formal (`E` of `typealias HashSet<E> = java.util.HashSet<E>`) is
                    // bounded by `Any?`; the Java target completes the same position from its own
                    // flexible bound `Any!`. Both are the declaration fallback.
                    actual == bound
                        || matches!(actual.kind(), TyKind::PlatformNullable(inner) if Ty::nullable(inner) == bound)
                }
                (
                    TyKind::Obj(symbolic_name, symbolic_args),
                    TyKind::Obj(actual_name, actual_args),
                ) => {
                    symbolic_name == actual_name
                        && (actual_args.is_empty()
                            && symbolic_args.iter().any(|&argument| {
                                formals.iter().any(|formal| {
                                    ty_mentions_param(argument, std::slice::from_ref(formal))
                                })
                            })
                            || symbolic_args.len() == actual_args.len()
                                && symbolic_args.iter().zip(actual_args.iter()).all(
                                    |(&symbolic, &actual)| {
                                        is_declaration_fallback(symbolic, actual, formals)
                                    },
                                ))
                }
                (TyKind::Nullable(symbolic), TyKind::Nullable(actual))
                | (TyKind::PlatformNullable(symbolic), TyKind::PlatformNullable(actual))
                | (TyKind::MutabilityFlexible(symbolic), TyKind::MutabilityFlexible(actual))
                | (TyKind::InProjection(symbolic), TyKind::InProjection(actual))
                | (TyKind::OutProjection(symbolic), TyKind::OutProjection(actual))
                | (TyKind::StarProjection(symbolic), TyKind::StarProjection(actual)) => {
                    is_declaration_fallback(symbolic, actual, formals)
                }
                _ => symbolic == actual,
            }
        }
        let declaration_fallback = !has_input_evidence
            && is_declaration_fallback(signature.ret, actual, &signature.formals);
        crate::trace_compiler!(
            "expected_call",
            "unbound constructor expression={expression:?} actual={actual:?} input_evidence={has_input_evidence} declaration_fallback={declaration_fallback} signature={:?}",
            (&signature.formals, signature.ret),
        );
        (actual == Ty::Error
            || ty_mentions_param(actual, &signature.formals)
            || declaration_fallback)
            .then_some(signature)
    }
}

/// The selected constructor's parameter shapes before classifier type-argument substitution. They
/// tell which classifier formals the call's own value arguments determine, so a constructor's
/// result template is input-constrained exactly when a function's would be.
fn constructor_parameter_shapes(constructor: &ResolvedConstructor) -> &[Ty] {
    match constructor {
        ResolvedConstructor::Source {
            declaration_params, ..
        } => declaration_params,
        ResolvedConstructor::Plain { member, .. }
        | ResolvedConstructor::PlainSlots { member, .. } => member.constructor_declaration_params(),
        ResolvedConstructor::Synthetic { ctor, .. } => {
            ctor.declaration.constructor_declaration_params()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selected_source_shape(declaration: u32) -> SelectedGenericCallShape {
        SelectedGenericCallShape::source_for_test(
            declaration,
            GenericSig {
                formals: vec![crate::types::TyParamName::new("T")],
                formal_bounds: vec![Vec::new()],
                receiver: None,
                params: Vec::new(),
                ret: Ty::ty_param("T", Ty::nullable(Ty::obj("kotlin/Any"))),
                return_policy: crate::libraries::GenericReturnPolicy::Exact,
            },
        )
    }

    #[test]
    fn a_recheck_cannot_commit_an_equal_shape_from_a_different_declaration() {
        let provisional = selected_source_shape(41);
        let selected = selected_source_shape(42);

        assert!(!provisional.can_reapply_completion_to(&selected));
        assert!(selected.can_reapply_completion_to(&selected_source_shape(42)));

        let mut changed_shape = selected_source_shape(42);
        changed_shape.signature.ret = Ty::String;
        assert!(!selected.can_reapply_completion_to(&changed_shape));

        let mut identityless = selected_source_shape(42);
        identityless.declaration = None;
        assert!(!identityless.can_reapply_completion_to(&identityless));
    }
}
