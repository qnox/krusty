//! Selection and checking of Kotlin's operator conventions.
//!
//! An operator call is an ordinary callable selection wearing source syntax: `a + b` picks `plus`,
//! `a[i] = v` picks `set`, `a in b` picks `contains`. This module owns that translation and the
//! argument checking that follows it, including the one input the syntax hides — the call's EXPECTED
//! RESULT, which a formal shared between an operator's result and its operands can only be settled
//! by (`Iterable<T>.plus(Iterable<T>): List<T>` against a declared `List<P>`).
//!
//! Extracted from the resolver root: the root is migration debt that may not grow, and this is a
//! cohesive responsibility with a narrow boundary — it consumes a receiver, a convention name and
//! the argument expressions, and returns the selected call's result type plus its resolved target.

use super::*;

pub type CompoundAssignmentTarget = ResolvedOperatorCall;

#[derive(Clone, Debug)]
pub struct ResolvedOperatorCall {
    /// The exact declaration selected for this convention.
    pub call: Box<ResolvedCall>,
    /// Generic facts for this call alone. A synthetic call never owns an operand's expression key.
    pub(crate) generic: Option<Box<SelectedGenericCall>>,
    pub(crate) arguments: Option<Box<SelectedArgumentCommitment>>,
}

impl std::ops::Deref for ResolvedOperatorCall {
    type Target = ResolvedCall;

    fn deref(&self) -> &ResolvedCall {
        &self.call
    }
}

impl ResolvedOperatorCall {
    pub(super) fn new(call: ResolvedCall, generic: Option<Box<SelectedGenericCall>>) -> Self {
        Self {
            call: Box::new(call),
            generic,
            arguments: None,
        }
    }

    pub fn is_extension(&self) -> bool {
        self.call.is_extension()
    }

    pub fn origin(&self) -> Option<&Origin> {
        match self.call.as_ref() {
            ResolvedCall::Member(member) => Some(&member.origin),
            ResolvedCall::Extension(extension) => Some(&extension.callable.origin),
            _ => None,
        }
    }

    /// Whether the operator this compound assignment desugars to is a `suspend` function — i.e.
    /// whether the statement is a SUSPENSION POINT. A compound assignment never appears as an
    /// `Expr::Call`, so a call-shaped scan cannot see this; the coroutine classification asks here.
    pub(crate) fn suspends(&self) -> bool {
        self.call.suspends()
    }
}

/// The name and kind of one operator candidate family.
struct OperatorCallableKind<'a> {
    name: &'a str,
    kind: crate::libraries::FnKind,
}

/// Exact classifier roles selected for a builtin operator that has no retained [`ResolvedCall`].
/// Builtin scalar arithmetic and increment/decrement lower directly, but their semantic access still
/// belongs to checking; diagnostic consumers must not reconstruct it from syntax or result types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SelectedBuiltinOperatorAccess {
    pub(super) dispatch_receiver: Option<TypeName>,
    pub(super) owner: Option<TypeName>,
    pub(super) extension_receiver: Option<TypeName>,
}

impl SelectedBuiltinOperatorAccess {
    pub(super) fn member(receiver: Ty) -> Option<Self> {
        let receiver = receiver.non_null().kotlin_class_internal();
        Some(Self {
            dispatch_receiver: receiver,
            owner: receiver,
            extension_receiver: None,
        })
        .filter(|access| access.dispatch_receiver.is_some())
    }

    pub(super) fn selected(call: &ResolvedCall) -> Option<Self> {
        let class_of = |ty: Ty| ty.non_null().kotlin_class_internal();
        Some(match call {
            ResolvedCall::Member(selected) => Self {
                dispatch_receiver: class_of(selected.receiver),
                owner: selected.member.owner,
                extension_receiver: None,
            },
            ResolvedCall::Companion(member) => Self {
                dispatch_receiver: None,
                owner: member.owner,
                extension_receiver: None,
            },
            ResolvedCall::Extension(call) => Self {
                dispatch_receiver: None,
                owner: None,
                extension_receiver: call.callable.source_receiver.and_then(class_of),
            },
            ResolvedCall::MemberExtension {
                owner,
                extension_receiver,
                ..
            } => Self {
                dispatch_receiver: None,
                owner: Some(*owner),
                extension_receiver: class_of(*extension_receiver),
            },
            ResolvedCall::TopLevel(_) | ResolvedCall::LocalFunction(_) => return None,
        })
    }
}

/// The synthetic-call key for a range syntax, paired with the declaration name `RangeKind` owns.
/// Membership, range expressions, and loops share the key so a mixed operand such as
/// `3f in 1.0..<3.0` is not rewritten through the wrong operator. Membership always selects this
/// declaration before its exact provider realization may authorize a direct comparison.
#[derive(Clone, Copy)]
pub(super) struct RangeConvention {
    pub(super) key: SyntheticOperatorCall,
    pub(super) name: &'static str,
}

pub(super) fn range_operator(kind: crate::ast::RangeKind) -> RangeConvention {
    let name = kind.operator_name();
    let key =
        SyntheticOperatorCall::from_name(name).expect("range syntax names a synthetic operator");
    RangeConvention { key, name }
}

/// One selected operator convention: its result, its resolved target, and what its selection
/// solved for the declaration's own type parameters.
struct SelectedOperator {
    ret: Ty,
    call: ResolvedCall,
    type_arguments: OperatorTypeArguments,
}

/// The declaration's generic signature, the selected call shape, and one solved argument per
/// declared formal (`None` when the selection left that formal unbound).
struct SolvedOperatorTypeArguments {
    signature: crate::libraries::GenericSig,
    call_sig: CallSig,
    arguments: Vec<Option<Ty>>,
}

/// The type arguments an operator selection solved, published only by the caller whose expression
/// IS that one call (`a + b`, `a..b`, `a < b`, and `contains` for `x in a..b`). A convention
/// selected for another expression's key (a loop range, a compound assignment receiver, the range
/// builder of an `in` range) does not own that key's single generic-call record.
enum OperatorTypeArguments {
    Solved(Box<SolvedOperatorTypeArguments>),
    Local(Option<Box<SelectedGenericCall>>),
    NotGeneric,
    /// The selection path committed its own generic facts (member extensions) or has none to
    /// commit here (local extensions and indexed `set`, which their own paths record).
    CommittedBySelection,
}

/// One operator convention selection: the receiver, the operand expressions, and the span the
/// diagnostic belongs to. Binary expressions, ranges, indexed stores, and `in` all select through
/// this same shape.
pub(super) struct OperatorCall<'a, 'scope> {
    pub(super) scope: &'a CheckerScope<'scope>,
    pub(super) site: ExprId,
    pub(super) receiver: Ty,
    /// The expression whose value is the receiver; `None` when no expression is.
    pub(super) operand: Option<ExprId>,
    pub(super) name: &'a str,
    pub(super) arg_tys: &'a [Ty],
    pub(super) arg_exprs: &'a [ExprId],
    pub(super) span: Span,
    pub(super) expected_result: Option<Ty>,
}

/// The single right-hand operand of a binary operator expression (`b` in `a + b`, `a..b`,
/// `a < b`): its checked type and its source expression.
pub(super) struct OperatorOperand {
    pub(super) ty: Ty,
    pub(super) expression: ExprId,
}

impl<'a> Checker<'a> {
    pub(super) fn resolve_operator_call(
        &mut self,
        request: OperatorCall<'_, '_>,
    ) -> Option<(Ty, ResolvedOperatorCall)> {
        let anchor = request.site;
        // A member-extension selection currently uses the ordinary expression commitment seam.
        // Transfer its result into this convention's payload and restore the operand's own facts.
        let prior_arguments = self.resolved_call_arg_slots.remove(&anchor);
        let prior = self.selected_generic_calls.remove(&anchor);
        let prior_intersection = self.inferred_expression_intersections.remove(&anchor);
        let selected = self.select_operator(request, None);
        let committed = self.selected_generic_calls.remove(&anchor);
        let arguments = self.resolved_call_arg_slots.remove(&anchor);
        if let Some(prior) = prior_arguments {
            self.resolved_call_arg_slots.insert(anchor, prior);
        }
        self.inferred_expression_intersections.remove(&anchor);
        if let Some(prior) = prior {
            self.selected_generic_calls.insert(anchor, prior);
        }
        if let Some(prior) = prior_intersection {
            self.inferred_expression_intersections.insert(anchor, prior);
        }
        let selected = selected?;
        let generic = match selected.type_arguments {
            OperatorTypeArguments::Solved(solved) => Some(self.selected_generic_call_facts(
                arguments.as_ref(),
                &solved.signature,
                &solved.call_sig,
                solved.arguments,
            )),
            OperatorTypeArguments::CommittedBySelection => committed,
            OperatorTypeArguments::Local(generic) => generic.map(|facts| *facts),
            OperatorTypeArguments::NotGeneric => None,
        };
        Some((
            selected.ret,
            ResolvedOperatorCall {
                call: Box::new(selected.call),
                generic: generic.map(Box::new),
                arguments: arguments.map(Box::new),
            },
        ))
    }

    fn zero_arg_operator_generic_facts(
        &self,
        selected: &crate::libraries::FunctionInfo,
        bindings: &crate::symbol_resolver::GSigBinds,
    ) -> Option<Box<SelectedGenericCall>> {
        let signature = selected.generic_sig.as_ref()?;
        let arguments = signature
            .formals
            .iter()
            .map(|formal| bindings.get(formal.as_str()).copied())
            .collect();
        Some(Box::new(self.selected_generic_call_facts(
            None,
            signature,
            &selected.call_sig,
            arguments,
        )))
    }

    fn local_operator_generic_facts(
        &self,
        selected: &SelectedLocalExtension,
    ) -> Option<Box<SelectedGenericCall>> {
        let signature = selected.signature.generic_sig.as_ref()?;
        let arguments = signature
            .formals
            .iter()
            .map(|formal| selected.bindings.get(formal.as_str()).copied())
            .collect();
        Some(Box::new(self.selected_generic_call_facts(
            None,
            signature,
            &selected.signature.call_sig(),
            arguments,
        )))
    }

    pub(super) fn committed_operator_call(
        &self,
        anchor: ExprId,
        call: ResolvedCall,
    ) -> ResolvedOperatorCall {
        ResolvedOperatorCall {
            call: Box::new(call),
            generic: self
                .selected_generic_calls
                .get(&anchor)
                .cloned()
                .map(Box::new),
            arguments: self
                .resolved_call_arg_slots
                .get(&anchor)
                .cloned()
                .map(Box::new),
        }
    }

    /// Select the convention `name` that the binary expression `expression` denotes (`a + b`,
    /// `a..b`) and record its target under the expression's synthetic operator call. Returns the
    /// convention's result.
    pub(super) fn select_binary_operator_expression(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        receiver: Ty,
        name: &str,
        operand: OperatorOperand,
        expected_result: Option<Ty>,
    ) -> Option<Ty> {
        let key = SyntheticOperatorCall::from_name(name)
            .expect("a binary operator expression names a synthetic operator");
        let (operand_ty, operand_expression) = (operand.ty, operand.expression);
        self.binary_operator_reported = false;
        let Some((ret, call)) = self.operator_expression_call_ret(
            scope,
            expression,
            receiver,
            name,
            operand,
            expected_result,
        ) else {
            // An inaccessible or ambiguous selection already carries kotlinc's diagnostic; the
            // expression must not add a second "operator cannot be applied" for it.
            return std::mem::take(&mut self.binary_operator_reported).then_some(Ty::Error);
        };
        if let Expr::Binary { lhs: receiver, .. } | Expr::RangeTo { lo: receiver, .. } =
            self.file.expr(expression)
        {
            self.narrow_operator_receiver(*receiver, &call);
        }
        if crate::fir::is_string_plus_call(&call) {
            self.record_concatenation_operand_smart_cast(scope, operand_expression, operand_ty);
        }
        let selection = self.committed_operator_call(expression, call);
        self.resolved_operator_calls
            .insert((expression, key), selection);
        Some(ret)
    }

    /// A concatenation appends a flow-narrowed stable read at its narrowed type, though
    /// `String.plus` takes `Any?`: record that narrowing as the operand's selected smart cast
    /// where its checked type differs from the read's declared type, for checked FIR to carry.
    fn record_concatenation_operand_smart_cast(
        &mut self,
        scope: &CheckerScope<'_>,
        operand: ExprId,
        narrowed: Ty,
    ) {
        let Some(path) = self.flow_read_path(operand) else {
            return;
        };
        let declared = StablePathRead::new(self).declared_ty(scope, &path);
        if declared.is_some_and(|declared| {
            declared != narrowed
                && !declared.mentions_error()
                && !narrowed.mentions_error()
                && self.receiver_is_assignable(narrowed, declared)
        }) {
            self.selected_value_smartcasts.insert(operand, narrowed);
        }
    }

    /// Select the `compareTo` convention a comparison expression (`a < b`) denotes. Only a
    /// convention returning `Int` is a comparison; its target is then recorded under the
    /// expression's synthetic `compareTo` call.
    pub(super) fn select_comparison_expression(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        receiver: Ty,
        operand: OperatorOperand,
    ) -> bool {
        match self.operator_expression_call_ret(
            scope,
            expression,
            receiver,
            "compareTo",
            operand,
            None,
        ) {
            Some((Ty::Int, call)) => {
                let selection = self.committed_operator_call(expression, call);
                self.resolved_operator_calls
                    .insert((expression, SyntheticOperatorCall::CompareTo), selection);
                true
            }
            Some(_) | None => false,
        }
    }

    /// Select the operator convention that `expression` itself denotes and publish the type
    /// arguments it solved under that expression, as every other generic call publishes them:
    /// `a + b` through `inline operator fun <reified T> T.plus(other: T)` passes the same reified
    /// `T` as the explicit `a.plus(b)`.
    fn operator_expression_call_ret(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        receiver: Ty,
        name: &str,
        operand: OperatorOperand,
        expected_result: Option<Ty>,
    ) -> Option<(Ty, ResolvedCall)> {
        // The operator's operand is a call argument: the selected parameter's fixed type types it.
        let outer_argument = self
            .checked_call_argument
            .committing
            .replace(operand.expression);
        let selected = self.select_operator(
            OperatorCall {
                scope,
                site: expression,
                receiver,
                operand: match self.file.expr(expression) {
                    Expr::Binary { lhs: left, .. } | Expr::RangeTo { lo: left, .. } => Some(*left),
                    _ => None,
                },
                name,
                arg_tys: &[operand.ty],
                arg_exprs: &[operand.expression],
                span: self.span(expression),
                expected_result,
            },
            None,
        );
        self.checked_call_argument.committing = outer_argument;
        let selected = selected?;
        self.publish_operator_type_arguments(expression, Some(selected.type_arguments));
        Some((selected.ret, selected.call))
    }

    /// Publish what an operator selection solved under the expression that IS that call.
    fn publish_operator_type_arguments(
        &mut self,
        expression: ExprId,
        type_arguments: Option<OperatorTypeArguments>,
    ) {
        match type_arguments {
            Some(OperatorTypeArguments::Solved(solved)) => {
                let SolvedOperatorTypeArguments {
                    signature,
                    call_sig,
                    arguments,
                } = *solved;
                self.replace_selected_generic_call(expression, &signature, &call_sig, arguments)
            }
            Some(OperatorTypeArguments::Local(generic)) => {
                self.clear_selected_generic_call(expression);
                if let Some(generic) = generic {
                    self.selected_generic_calls.insert(expression, *generic);
                }
            }
            Some(OperatorTypeArguments::NotGeneric) => self.clear_selected_generic_call(expression),
            Some(OperatorTypeArguments::CommittedBySelection) | None => {}
        }
    }

    /// The bound of a type-parameter receiver whose members answer the operator `name`, recorded
    /// for the receiver expression as a member call records it. Extensions apply to the receiver
    /// itself, so only an applicable member of a bound changes the view; a nullable receiver has no
    /// member to offer.
    fn operator_member_view(
        &mut self,
        scope: &CheckerScope<'_>,
        operand: Option<ExprId>,
        receiver: Ty,
        name: &str,
        args: &[crate::symbol_resolver::CallArgKind],
    ) -> Ty {
        let Some(operand) = operand else {
            return receiver;
        };
        if self
            .semantic_tparam_extra_bounds(scope, receiver)
            .is_empty()
            || crate::assignable::can_be_null(self, receiver)
        {
            return receiver;
        }
        let Some(bound) = self.type_parameter_member_receiver(scope, receiver, name) else {
            return receiver;
        };
        let (mut members, properties) = self.stable_receiver_callables(bound, name).into_parts();
        members.overloads.retain(|candidate| {
            candidate.kind == crate::libraries::FnKind::Member
                && candidate.context_count == 0
                && (candidate.flags.operator || candidate.flags.infix)
                && self.member_candidate_accessible(candidate, Some(bound))
        });
        let members = crate::libraries::Callables::from_parts(members, properties);
        use crate::symbol_resolver::CandidateSelection;
        let resolver = self.resolver();
        let applicable = match name {
            "get" => !matches!(
                resolver.select_receiver_indexed_get_function_with_params(
                    bound,
                    args,
                    &[],
                    &members,
                    None,
                ),
                CandidateSelection::None
            ),
            "set" => !matches!(
                resolver.select_receiver_indexed_set_function_with_params(
                    bound,
                    name,
                    args,
                    &[],
                    &members,
                ),
                CandidateSelection::None
            ),
            _ => !matches!(
                resolver.select_receiver_function_with_params_tracking(
                    bound,
                    name,
                    crate::symbol_resolver::FamilyArguments::Shared(args),
                    &[],
                    &members,
                    None,
                ),
                CandidateSelection::None
            ),
        };
        drop(resolver);
        if !applicable {
            return receiver;
        }
        self.selected_bound_receivers.insert(operand, bound);
        bound
    }

    /// The operands of `array[indices]`: the receiver type its `get` is selected on (the already
    /// selected one of a safe access, else the array's), then the index types and argument kinds.
    pub(super) fn indexed_operands(
        &mut self,
        scope: &CheckerScope<'_>,
        array: ExprId,
        selected: Option<Ty>,
        indices: &[ExprId],
    ) -> (Ty, Vec<Ty>, Vec<crate::symbol_resolver::CallArgKind>) {
        let at = selected.unwrap_or_else(|| self.expr(scope, array));
        let index_tys = indices
            .iter()
            .map(|&index| self.expr(scope, index))
            .collect();
        if at == Ty::Error {
            return (at, index_tys, Vec::new());
        }
        let kinds = self.checked_call_arg_kinds(scope, indices);
        let at = match selected {
            Some(selected) => selected,
            None => self.indexed_receiver(scope, array, at, &kinds),
        };
        let at = self.operator_member_view(scope, Some(array), at, "get", &kinds);
        (at, index_tys, kinds)
    }

    /// Shared operator selection with an optional checked semantic view of the arguments. Range
    /// membership uses this only to authorize a direct comparison through a type parameter's
    /// declared primitive bound; the ordinary call path always derives kinds from source values.
    fn select_operator(
        &mut self,
        call: OperatorCall<'_, '_>,
        checked_argument_kinds: Option<Vec<crate::symbol_resolver::CallArgKind>>,
    ) -> Option<SelectedOperator> {
        let OperatorCall {
            scope,
            site,
            receiver,
            operand,
            name,
            arg_tys,
            arg_exprs,
            span,
            expected_result,
        } = call;
        let arg_kinds =
            checked_argument_kinds.unwrap_or_else(|| self.call_arg_kinds(scope, arg_exprs));
        // A type parameter's operator may be declared by a later bound, as a named member may.
        let receiver = self.operator_member_view(scope, operand, receiver, name, &arg_kinds);
        // A value typed by a capture selects its operators through the bound the capture reads.
        let receiver = match receiver.kind() {
            TyKind::Captured(_, bounds) => bounds.upper,
            _ => receiver,
        };
        // `downTo` and the legacy `until` range spellings are represented by RangeKind in the AST,
        // but their Kotlin declarations are `infix`, not `operator`. They still go through the same
        // semantic callable selection and checked-FIR handoff as the operator range conventions.
        let accepts_range_infix = matches!(name, "downTo" | "until");
        let has_convention_modifier =
            |operator: bool, infix: bool| operator || (accepts_range_infix && infix);
        if name == "set" {
            self.indexed_operator_ambiguous = false;
            let (mut functions, properties) =
                self.stable_receiver_callables(receiver, name).into_parts();
            let resolver = self.resolver();
            functions.overloads.retain(|candidate| {
                candidate.flags.operator
                    && (candidate.kind == crate::libraries::FnKind::Member
                        || self.source_callable_visible(candidate))
                    && (candidate.kind != crate::libraries::FnKind::Member
                        || candidate.context_count == 0)
            });
            let callables = crate::libraries::Callables::from_parts(functions, properties);
            let indexed = resolver.select_receiver_indexed_set_function_with_params(
                receiver,
                name,
                &arg_kinds,
                &[],
                &callables,
            );
            drop(resolver);
            let (selected, params, ret, bindings) = match indexed {
                crate::symbol_resolver::CandidateSelection::Selected(selected) => selected,
                crate::symbol_resolver::CandidateSelection::Ambiguous => {
                    self.indexed_operator_ambiguous = true;
                    self.diags.error(
                        span,
                        "overload resolution ambiguity for operator 'set'".to_string(),
                    );
                    return None;
                }
                crate::symbol_resolver::CandidateSelection::None => {
                    return match self.member_extension_operator_call(
                        scope,
                        CallArgs {
                            call: site,
                            args: arg_exprs,
                            arg_tys,
                        },
                        receiver,
                        name,
                        span,
                    ) {
                        Ok(selected) => selected.map(|(ret, call)| SelectedOperator {
                            ret,
                            call,
                            type_arguments: OperatorTypeArguments::CommittedBySelection,
                        }),
                        Err(()) => {
                            self.indexed_operator_ambiguous = true;
                            self.diags.error(
                                span,
                                "overload resolution ambiguity for operator 'set'".to_string(),
                            );
                            None
                        }
                    };
                }
            };
            let vararg = selected
                .call_sig
                .vararg_index
                .and_then(|index| index.checked_sub(selected.context_count));
            let signature = selected.semantic_signature();
            let parameters = IndexedOperatorParameters {
                params: &params,
                vararg,
                signature: Some(&*signature),
            };
            if !self.expect_indexed_operator_params(scope, parameters, true, arg_exprs, arg_tys) {
                return None;
            }
            let semantic = selected.semantic_signature();
            let context_count = selected.context_count.min(semantic.params.len());
            let context_args = if context_count == 0 {
                Vec::new()
            } else if let Some(context) =
                self.select_context_arguments(scope, &semantic.params[..context_count])
            {
                context
            } else {
                self.diags.error(
                    span,
                    "no implicit value is available for the context parameters".to_string(),
                );
                return None;
            };
            if selected.kind == crate::libraries::FnKind::Member
                && !self.callable_accessible(
                    selected.visibility,
                    selected.callable.owner,
                    selected.callable.external_identity,
                )
            {
                self.reject_callable_if_inaccessible(
                    selected.visibility,
                    name,
                    selected.callable.owner,
                    selected.callable.external_identity,
                    span,
                );
                return None;
            }
            let defaults = self.require_value_parameter_defaults(
                site,
                &selected.call_sig.param_defaults,
                context_count,
                params.len(),
            )?;
            if !self.commit_indexed_write_arguments(
                scope,
                CallArgs {
                    call: site,
                    args: arg_exprs,
                    arg_tys,
                },
                &params,
                vararg,
                defaults,
            ) {
                return None;
            }
            self.note_java_nullable_indexed(site, &selected, &params, vararg, arg_exprs, true);
            let target = if selected.kind == crate::libraries::FnKind::Member {
                let mut member = selected.member_with_return(ret);
                member.params = params;
                ResolvedCall::Member(crate::symbol_resolver::ResolvedMember {
                    actualized_expect_member: false,
                    receiver,
                    declaring_receiver: None,
                    physical_params: selected.callable.physical_params.to_vec(),
                    context_args: context_args.into_iter().map(Some).collect(),
                    ret,
                    member,
                    projected_return_hazard: selected.projected_return_hazard,
                    suspend: selected.flags.suspend,
                    origin: selected.callable.origin.clone(),
                })
            } else {
                let mut callable = selected.callable.clone();
                callable.ret = ret;
                ResolvedCall::source_extension(ResolvedSourceExtensionCall {
                    callable,
                    receiver,
                    params,
                    context_args: context_args.into_iter().map(Some).collect(),
                    ret,
                    source: selected.source_key,
                    stable_declaration: selected.stable_declaration,
                    vararg: vararg.is_some(),
                    vararg_index: vararg,
                    param_default_values: selected
                        .default_values
                        .get(selected.context_count..)
                        .unwrap_or_default()
                        .to_vec(),
                })
            };
            return Some(SelectedOperator {
                ret,
                call: target,
                type_arguments: Self::solved_operator_type_arguments(&selected, &bindings),
            });
        }
        crate::trace_compiler!(
            "resolve",
            "operator extension inventory name={name} receiver={receiver:?} candidates={:?}",
            self.stable_receiver_callables(receiver, name)
                .functions()
                .iter()
                .map(|candidate| (
                    candidate.flags.operator,
                    candidate.semantic_receiver(),
                    candidate.semantic_params().to_vec(),
                    candidate.applied_params().to_vec(),
                ))
                .collect::<Vec<_>>()
        );
        let (mut functions, properties) =
            self.stable_receiver_callables(receiver, name).into_parts();
        functions.overloads.retain(|candidate| {
            has_convention_modifier(candidate.flags.operator, candidate.flags.infix)
                && (candidate.kind == crate::libraries::FnKind::Member
                    || self.source_callable_visible(candidate))
                && (candidate.kind != crate::libraries::FnKind::Member
                    || candidate.context_count == 0)
        });
        // The member rung resolves only with a member this site can see. One it cannot see stays
        // in the final selection below, ranked under every accessible candidate.
        let mut members = functions.clone();
        members.overloads.retain(|candidate| {
            candidate.kind == crate::libraries::FnKind::Member
                && self.member_candidate_accessible(candidate, Some(receiver))
        });
        let members = crate::libraries::Callables::Functions(members);
        let callables = crate::libraries::Callables::from_parts(functions, properties);
        let member_applicable = {
            !matches!(
                self.resolver()
                    .select_receiver_function_with_params_tracking(
                        receiver,
                        name,
                        crate::symbol_resolver::FamilyArguments::Shared(&arg_kinds),
                        &[],
                        &members,
                        None,
                    ),
                crate::symbol_resolver::CandidateSelection::None
            )
        };
        if !member_applicable {
            match self.select_local_extension_candidate(
                scope,
                name,
                LocalExtensionSelectionRequest {
                    receiver,
                    args: arg_exprs,
                    arg_tys,
                    argument_names: None,
                    trailing_lambda: false,
                    supplied_type_arguments: None,
                },
            ) {
                LocalExtensionSelection::Selected(selected)
                    if has_convention_modifier(
                        selected.signature.is_operator(),
                        selected.signature.is_infix(),
                    ) =>
                {
                    let context_count = selected
                        .signature
                        .context_count
                        .min(selected.signature.params.len());
                    self.expect_call_args(
                        scope,
                        &selected.signature.params[context_count..],
                        selected.signature.vararg(),
                        arg_exprs,
                        arg_tys,
                    );
                    let ret = selected.signature.ret;
                    let generic = self.local_operator_generic_facts(&selected);
                    self.record_local_function_receiver_uses_at(
                        scope,
                        super::capture_field_order::CaptureReadSite::Expr(site),
                        selected.statement,
                    );
                    let type_arguments =
                        super::local_call_applicability::bound_local_type_arguments(
                            &selected.signature,
                            &selected.bindings,
                        );
                    return Some(SelectedOperator {
                        ret,
                        call: ResolvedCall::LocalFunction(Box::new(ResolvedLocalFunctionCall {
                            stmt_id: selected.statement,
                            sig: selected.signature,
                            provided_arg_count: arg_exprs.len(),
                            context_args: selected.context_args,
                            receiver: None,
                            type_arguments,
                        })),
                        type_arguments: OperatorTypeArguments::Local(generic),
                    });
                }
                LocalExtensionSelection::Selected(_)
                | LocalExtensionSelection::Ambiguous
                | LocalExtensionSelection::None => {}
            }
            match self.member_extension_operator_call(
                scope,
                CallArgs {
                    call: site,
                    args: arg_exprs,
                    arg_tys,
                },
                receiver,
                name,
                span,
            ) {
                Ok(Some((ret, call))) => {
                    return Some(SelectedOperator {
                        ret,
                        call,
                        type_arguments: OperatorTypeArguments::CommittedBySelection,
                    })
                }
                Ok(None) => {}
                Err(()) => {
                    self.diags.error(
                        span,
                        format!("overload resolution ambiguity for member '{name}'"),
                    );
                    return None;
                }
            }
        }
        let resolver = self.resolver();
        // The expected result joins the receiver and the arguments as an input to the ONE
        // instantiation that yields the parameter vector, the result type and the recorded target,
        // so they cannot disagree about a formal the result and the operands share.
        let crate::symbol_resolver::SelectedReceiverFunction {
            function: selected,
            params,
            ret,
            bindings,
            ..
        } = match resolver.select_receiver_function_with_applied_receiver_tracking(
            receiver,
            name,
            crate::symbol_resolver::FamilyArguments::Shared(&arg_kinds),
            &[],
            &callables,
            expected_result,
        ) {
            crate::symbol_resolver::ReceiverFunctionSelection::Selected(selected) => *selected,
            crate::symbol_resolver::ReceiverFunctionSelection::Ambiguous(candidates)
                if matches!(self.file.expr(site), Expr::Binary { .. }) =>
            {
                drop(resolver);
                self.report_callable_ambiguity(scope, site, name, &candidates);
                self.binary_operator_reported = true;
                return None;
            }
            crate::symbol_resolver::ReceiverFunctionSelection::None
            | crate::symbol_resolver::ReceiverFunctionSelection::Ambiguous(_) => return None,
        };
        let semantic = selected.semantic_signature();
        let context_count = selected.context_count.min(semantic.params.len());
        let context_args = if context_count == 0 {
            Vec::new()
        } else if let Some(context) =
            self.select_context_arguments(scope, &semantic.params[..context_count])
        {
            context
        } else {
            self.diags.error(
                span,
                "no implicit value is available for the context parameters".to_string(),
            );
            return None;
        };
        if selected.kind == crate::libraries::FnKind::Member
            && matches!(self.file.expr(site), Expr::Binary { .. })
            && self.reject_function_if_inaccessible(
                &selected,
                selected.callable.owner,
                self.call_callee_name_span(site),
            )
        {
            self.binary_operator_reported = true;
            return None;
        }
        if selected.kind == crate::libraries::FnKind::Member
            && !self.callable_accessible(
                selected.visibility,
                selected.callable.owner,
                selected.callable.external_identity,
            )
        {
            self.reject_callable_if_inaccessible(
                selected.visibility,
                name,
                selected.callable.owner,
                selected.callable.external_identity,
                span,
            );
            return None;
        }
        self.expect_call_args_declared(
            scope,
            &params,
            &semantic.params[context_count..],
            arg_exprs,
            arg_tys,
        );
        self.note_java_nullable_operands(
            site,
            &selected,
            arg_exprs,
            params.iter().copied().enumerate(),
        );
        let target = if selected.kind == crate::libraries::FnKind::Member {
            selected_member_call(receiver, &selected, params, ret)
        } else {
            let vararg = selected
                .call_sig
                .vararg_index
                .and_then(|index| index.checked_sub(selected.context_count));
            let mut callable = selected.callable.clone();
            callable.ret = ret;
            ResolvedCall::source_extension(ResolvedSourceExtensionCall {
                callable,
                receiver,
                params,
                context_args: context_args.into_iter().map(Some).collect(),
                ret,
                source: selected.source_key,
                stable_declaration: selected.stable_declaration,
                vararg: vararg.is_some(),
                vararg_index: vararg,
                param_default_values: selected
                    .default_values
                    .get(selected.context_count..)
                    .unwrap_or_default()
                    .to_vec(),
            })
        };
        let type_arguments = Self::solved_operator_type_arguments(&selected, &bindings);
        Some(SelectedOperator {
            ret,
            call: target,
            type_arguments,
        })
    }

    fn solved_operator_type_arguments(
        selected: &crate::libraries::FunctionInfo,
        bindings: &crate::symbol_resolver::GSigBinds,
    ) -> OperatorTypeArguments {
        match selected.generic_sig.as_ref() {
            Some(signature) => {
                OperatorTypeArguments::Solved(Box::new(SolvedOperatorTypeArguments {
                    arguments: signature
                        .formals
                        .iter()
                        .map(|formal| bindings.get(formal.as_str()).copied())
                        .collect(),
                    signature: signature.clone(),
                    call_sig: selected.call_sig.clone(),
                }))
            }
            None => OperatorTypeArguments::NotGeneric,
        }
    }

    /// Parameter types of the one applicable operator overload, before any postponed argument body is
    /// checked. Members and in-scope extensions are selected from the same federated callable set.
    pub(super) fn selected_operator_params(
        &mut self,
        scope: &CheckerScope<'_>,
        receiver: Ty,
        name: &str,
        args: &[ExprId],
    ) -> Option<Vec<Ty>> {
        // The caller checks the arguments again, in source order, once their parameters are known.
        // What they prove here (`a[0] = f(x) + (x as String)`) must not reach that check.
        let entry = scope.flow_snapshot();
        let argument_kinds = self.call_arg_kinds(&scope.child(ScopeKind::Block), args);
        scope.restore_flow(&entry);
        let (mut functions, _) = self.stable_receiver_callables(receiver, name).into_parts();
        let resolver = self.resolver();
        functions.overloads.retain(|candidate| {
            candidate.flags.operator
                && self.source_callable_visible(candidate)
                && (candidate.kind != crate::libraries::FnKind::Member
                    || candidate.context_count == 0)
        });
        let argument_kinds =
            self.postponed_collection_literal_kinds(args, argument_kinds, &functions.overloads);
        let callables = crate::libraries::Callables::Functions(functions);
        if name == "set" {
            match resolver.select_receiver_indexed_set_function_with_params(
                receiver,
                name,
                &argument_kinds,
                &[],
                &callables,
            ) {
                crate::symbol_resolver::CandidateSelection::Selected((_, params, _, _)) => {
                    Some(params)
                }
                crate::symbol_resolver::CandidateSelection::None
                | crate::symbol_resolver::CandidateSelection::Ambiguous => None,
            }
        } else {
            resolver
                .select_receiver_function_with_params(
                    receiver,
                    name,
                    &argument_kinds,
                    &[],
                    &callables,
                )
                .map(|(_, params)| params)
        }
    }

    pub(super) fn resolve_in_range_expression(
        &mut self,
        scope: &CheckerScope<'_>,
        e: ExprId,
        value: ExprId,
        start: ExprId,
        end: ExprId,
        kind: crate::ast::RangeKind,
    ) -> Ty {
        let convention = range_operator(kind);
        for operator in [convention.key, SyntheticOperatorCall::Contains] {
            self.resolved_operator_calls.remove(&(e, operator));
            self.resolved_builtin_operator_accesses
                .remove(&(e, operator));
        }
        let t = {
            let vt = self.expr(scope, value);
            let st = self.expr(scope, start);
            let et = self.expr(scope, end);
            let operands = InRangeOperands {
                expression: e,
                kind,
                value_ty: vt,
            };
            let Some((range_ty, range_call)) = self.resolve_operator_call(OperatorCall {
                scope,
                site: e,
                receiver: st,
                operand: Some(start),
                name: convention.name,
                arg_tys: &[et],
                arg_exprs: &[end],
                span: self.span(e),
                expected_result: None,
            }) else {
                self.diags.error(
                    self.span(e),
                    format!(
                        "operator '{}' cannot be applied to '{}' and '{}'",
                        convention.name,
                        st.source_name(),
                        et.source_name()
                    ),
                );
                return self.set(e, Ty::Error);
            };
            self.narrow_operator_receiver(start, &range_call);
            // kotlinc desugars every membership in a range through the ordinary declarations
            // `a.rangeTo(b).contains(x)`; its `RangeContainsLowering` compares the value with the
            // bounds of a range literal only after inlining. Common counted-loop realization does
            // the same from the selected declarations, so resolution selects both calls here.
            let contains = self.range_contains_call(scope, e, range_ty, vt, value);
            let contains = contains.map(|selected| {
                self.publish_operator_type_arguments(e, Some(selected.type_arguments));
                (selected.ret, self.committed_operator_call(e, selected.call))
            });
            self.finish_range_contains(&operands, range_ty, range_call, contains)
        };
        self.set(e, t)
    }

    /// The `contains` operator call testing membership of `value` in a range of `range_ty`.
    fn range_contains_call(
        &mut self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
        range_ty: Ty,
        value_ty: Ty,
        value: ExprId,
    ) -> Option<SelectedOperator> {
        self.select_operator(
            OperatorCall {
                scope,
                site: expression,
                receiver: range_ty,
                operand: None,
                name: "contains",
                arg_tys: &[value_ty],
                arg_exprs: &[value],
                span: self.span(expression),
                expected_result: None,
            },
            None,
        )
    }

    fn finish_range_contains(
        &mut self,
        operands: &InRangeOperands,
        range_ty: Ty,
        range_call: ResolvedOperatorCall,
        contains: Option<(Ty, ResolvedOperatorCall)>,
    ) -> Ty {
        let Some((Ty::Boolean, contains_call)) = contains else {
            self.diags.error(
                self.span(operands.expression),
                format!(
                    "operator 'contains' cannot be applied to range '{}' and '{}'",
                    range_ty.source_name(),
                    operands.value_ty.source_name()
                ),
            );
            return Ty::Error;
        };
        self.resolved_operator_calls.insert(
            (operands.expression, range_operator(operands.kind).key),
            range_call,
        );
        self.resolved_operator_calls.insert(
            (operands.expression, SyntheticOperatorCall::Contains),
            contains_call,
        );
        Ty::Boolean
    }
}

/// The call target of a selected member operator over `receiver`.
fn selected_member_call(
    receiver: Ty,
    selected: &crate::libraries::FunctionInfo,
    params: Vec<Ty>,
    ret: Ty,
) -> ResolvedCall {
    let mut member = selected.member_with_return(ret);
    member.params = params;
    ResolvedCall::Member(crate::symbol_resolver::ResolvedMember {
        actualized_expect_member: false,
        receiver,
        declaring_receiver: None,
        physical_params: selected.callable.physical_params.to_vec(),
        context_args: Vec::new(),
        ret,
        member,
        projected_return_hazard: selected.projected_return_hazard,
        suspend: selected.flags.suspend,
        origin: selected.callable.origin.clone(),
    })
}

struct InRangeOperands {
    expression: ExprId,
    kind: crate::ast::RangeKind,
    value_ty: Ty,
}

/// Names of Kotlin's primitive operator/bitwise/conversion-overloadable methods. An explicit call
/// of one of these on a primitive receiver binds to the builtin operator, not a user extension.
pub(super) fn is_builtin_operator_method(name: &str) -> bool {
    matches!(
        name,
        "plus"
            | "minus"
            | "times"
            | "div"
            | "rem"
            | "inc"
            | "dec"
            | "unaryPlus"
            | "unaryMinus"
            | "and"
            | "or"
            | "xor"
            | "inv"
            | "shl"
            | "shr"
            | "ushr"
            | "compareTo"
    )
}

pub(super) fn builtin_unary_result(
    platform: &dyn SemanticPlatform,
    operand: Ty,
    operator: UnOp,
) -> Option<Ty> {
    let operand = operand
        .platform_lower_bound()
        .unboxed_primitive()
        .or_else(|| platform.boxed_primitive(operand))
        .unwrap_or(operand);
    match operator {
        UnOp::Neg | UnOp::Plus if operand.is_numeric() => Some(match operand {
            Ty::Byte | Ty::Short => Ty::Int,
            _ => operand,
        }),
        UnOp::Not if operand == Ty::Boolean => Some(Ty::Boolean),
        UnOp::Neg | UnOp::Not | UnOp::Plus => None,
    }
}

pub(super) fn builtin_inc_dec_result(operand: Ty) -> Option<Ty> {
    operand.is_numeric_or_char().then_some(operand)
}

impl Checker<'_> {
    /// The value arguments of a selected non-vararg call whose `applied` parameter types are known
    /// beside the `declared` ones, before the call's type variables are bound. A platform argument
    /// is committed to non-null only when the declared type excludes null, so the applied type
    /// alone (`T` bound to `BigDecimal!`) cannot decide it.
    fn expect_call_args_declared(
        &mut self,
        scope: &CheckerScope<'_>,
        applied: &[Ty],
        declared: &[Ty],
        args: &[ExprId],
        arg_tys: &[Ty],
    ) {
        for (i, (&expected, &actual)) in applied.iter().zip(arg_tys).enumerate() {
            let declared = declared.get(i).copied().unwrap_or(expected);
            self.expect_call_arg_labeled(
                scope,
                ParameterTypeExpectation::new(expected, declared),
                args[i],
                actual,
                false,
                None,
            );
        }
    }

    fn selected_zero_arg_operator_from_callables(
        &mut self,
        scope: &CheckerScope<'_>,
        site: Option<IncDecSite>,
        recv: Ty,
        operator: OperatorCallableKind<'_>,
        diagnostic_spans: Option<(Span, Span)>,
        callables: &crate::libraries::Callables,
    ) -> Result<Option<ResolvedOperatorCall>, ()> {
        let OperatorCallableKind { name, kind } = operator;
        let selected = {
            let resolver = self.resolver();
            let (mut functions, _) = callables.clone().into_parts();
            // The member rung resolves only with a member this site can see. One it cannot see
            // competes on the last rung, ranked under every accessible candidate there.
            functions.overloads.retain(|candidate| {
                let member = candidate.kind == crate::libraries::FnKind::Member;
                match kind {
                    crate::libraries::FnKind::Member => {
                        member && self.member_candidate_accessible(candidate, Some(recv))
                    }
                    _ if member => !self.member_candidate_accessible(candidate, Some(recv)),
                    _ => candidate.kind == kind && self.source_callable_visible(candidate),
                }
            });
            let callables = crate::libraries::Callables::Functions(functions);
            resolver.select_receiver_function_with_applied_receiver_tracking(
                recv,
                name,
                crate::symbol_resolver::FamilyArguments::Shared(&[]),
                &[],
                &callables,
                None,
            )
        };
        let crate::symbol_resolver::SelectedReceiverFunction {
            function: selected,
            params,
            ret,
            bindings,
            ..
        } = match selected {
            crate::symbol_resolver::ReceiverFunctionSelection::Selected(selected) => *selected,
            crate::symbol_resolver::ReceiverFunctionSelection::None => return Ok(None),
            crate::symbol_resolver::ReceiverFunctionSelection::Ambiguous(_) => {
                if let Some((span, _)) = diagnostic_spans {
                    self.diags.error(
                        span,
                        format!("overload resolution ambiguity for operator '{name}'"),
                    );
                }
                return Err(());
            }
        };
        let anchor = match site {
            Some(IncDecSite::Expression(expression)) => Some(expression),
            _ => None,
        };
        let generic = self.zero_arg_operator_generic_facts(&selected, &bindings);
        let value_context_count = selected
            .context_count
            .min(selected.call_sig.param_names.len());
        let value_call_sig = selected.call_sig.suffix(value_context_count);
        if (0..params.len()).any(|parameter| {
            value_call_sig.vararg_index != Some(parameter)
                && !value_call_sig.param_has_default(parameter)
        }) {
            return Ok(None);
        }
        let value_parameter_count = params.len();
        let make_target = |checker: &Self, call, generic| {
            let arguments = (value_parameter_count != 0)
                .then(|| anchor.and_then(|anchor| checker.resolved_call_arg_slots.get(&anchor)))
                .flatten()
                .cloned()
                .map(Box::new);
            ResolvedOperatorCall {
                call: Box::new(call),
                generic,
                arguments,
            }
        };
        if !selected.flags.operator {
            if let Some((span, _)) = diagnostic_spans {
                if !self.report_required_operator_modifier(scope, recv, name, &[], span) {
                    self.diags.error(
                        span,
                        format!("'operator' modifier is required on '{name}'."),
                    );
                }
            }
            return Err(());
        }
        let semantic = selected.semantic_signature();
        let context_count = selected.context_count.min(semantic.params.len());
        let context_args = if context_count == 0 {
            Vec::new()
        } else if let Some(context) =
            self.select_context_arguments(scope, &semantic.params[..context_count])
        {
            context
        } else {
            if let Some((span, _)) = diagnostic_spans {
                self.diags.error(
                    span,
                    "no implicit value is available for the context parameters".to_string(),
                );
            }
            return Err(());
        };
        if selected.kind == crate::libraries::FnKind::Member {
            if context_count != 0 {
                if let Some((_, span)) = diagnostic_spans {
                    self.diags.error(
                        span,
                        format!(
                            "krusty: context-parameter operator convention '{name}' is not supported"
                        ),
                    );
                }
                return Err(());
            }
            let mut member = selected.member_with_return(ret);
            member.params = params;
            let resolved =
                crate::symbol_resolver::ResolvedMember::from_function(recv, &selected, member, ret);
            let owner = resolved
                .member
                .owner
                .expect("a selected convention member has a declaring classifier");
            if !self.selected_member_accessible(&resolved, owner)
                && !diagnostic_spans
                    .is_some_and(|_| self.suppresses_diagnostic("INVISIBLE_REFERENCE"))
            {
                if let Some((_, span)) = diagnostic_spans {
                    let visibility = match selected.visibility {
                        Visibility::Private => "private",
                        Visibility::Protected => "protected",
                        Visibility::Internal => "internal",
                        Visibility::PackagePrivate => "package-private",
                        Visibility::Public => "public",
                    };
                    self.diags.error_named(
                        span,
                        crate::diag::names::INVISIBLE_REFERENCE,
                        format!(
                            "cannot access '{name}': it is {visibility} in '{}'",
                            owner.render()
                        ),
                    );
                }
                return Err(());
            }
            if !self.record_zero_arg_operator_slots(
                site,
                name,
                value_parameter_count,
                &selected.call_sig.param_defaults,
                value_context_count,
            ) {
                return Err(());
            }
            return Ok(Some(make_target(
                self,
                ResolvedCall::Member(resolved),
                generic,
            )));
        }
        let mut callable = selected.callable.clone();
        callable.ret = ret;
        if !self.record_zero_arg_operator_slots(
            site,
            name,
            value_parameter_count,
            &selected.call_sig.param_defaults,
            value_context_count,
        ) {
            return Err(());
        }
        let call = ResolvedCall::source_extension(ResolvedSourceExtensionCall {
            callable,
            receiver: recv,
            params,
            context_args: context_args.into_iter().map(Some).collect(),
            ret,
            source: selected.source_key,
            stable_declaration: selected.stable_declaration,
            vararg: false,
            vararg_index: None,
            param_default_values: Vec::new(),
        });
        Ok(Some(make_target(self, call, generic)))
    }

    /// The member `name` of `recv` taking no arguments, selected without the extension rungs and
    /// without diagnostics.
    pub(super) fn zero_arg_member_operator_call(
        &mut self,
        scope: &CheckerScope<'_>,
        site: Option<IncDecSite>,
        recv: Ty,
        name: &str,
    ) -> Option<ResolvedOperatorCall> {
        // kotlinc's `specializeIteratorIfPossible` takes the member with no value parameters at
        // all: a context parameter is one, so a contextual overload is not a candidate.
        let (mut functions, rest) = self.stable_receiver_callables(recv, name).into_parts();
        functions
            .overloads
            .retain(|candidate| candidate.context_count == 0);
        let callables = crate::libraries::Callables::from_parts(functions, rest);
        self.selected_zero_arg_operator_from_callables(
            scope,
            site,
            recv,
            OperatorCallableKind {
                name,
                kind: crate::libraries::FnKind::Member,
            },
            None,
            &callables,
        )
        .ok()
        .flatten()
    }

    pub(super) fn zero_arg_operator_call(
        &mut self,
        scope: &CheckerScope<'_>,
        site: Option<IncDecSite>,
        recv: Ty,
        name: &str,
        span: Span,
        operator_span: Option<Span>,
    ) -> Result<Option<ResolvedOperatorCall>, ()> {
        let recv = match site {
            Some(IncDecSite::Expression(site)) => match self.file.expr(site) {
                Expr::Unary { operand, .. } => {
                    self.operator_member_view(scope, Some(*operand), recv, name, &[])
                }
                _ => recv,
            },
            _ => recv,
        };
        // Collect the semantic family once. Member and extension overload selection are distinct
        // precedence rungs around member extensions, but neither may repeat hierarchy/import walks.
        let callables = self.stable_receiver_callables(recv, name);
        let diagnostic_spans = operator_span.map(|operator| (operator, span));
        if let Some(target) = self.selected_zero_arg_operator_from_callables(
            scope,
            site,
            recv,
            OperatorCallableKind {
                name,
                kind: crate::libraries::FnKind::Member,
            },
            diagnostic_spans,
            &callables,
        )? {
            return Ok(Some(target));
        }
        match self.select_local_extension_candidate(
            scope,
            name,
            LocalExtensionSelectionRequest {
                receiver: recv,
                args: &[],
                arg_tys: &[],
                argument_names: None,
                trailing_lambda: false,
                supplied_type_arguments: None,
            },
        ) {
            LocalExtensionSelection::Selected(selected) => {
                if !selected.signature.is_operator() {
                    if let Some(operator_span) = operator_span {
                        self.diags.error(
                            operator_span,
                            format!("'operator' modifier is required on '{name}'."),
                        );
                    }
                    return Err(());
                }
                let generic = self.local_operator_generic_facts(&selected);
                if let Some(site) = site {
                    let read_site = match site {
                        IncDecSite::Expression(expression) => {
                            super::capture_field_order::CaptureReadSite::Expr(expression)
                        }
                        IncDecSite::Statement(statement) => {
                            super::capture_field_order::CaptureReadSite::Stmt(statement)
                        }
                    };
                    self.record_local_function_receiver_uses_at(
                        scope,
                        read_site,
                        selected.statement,
                    );
                }
                let type_arguments = super::local_call_applicability::bound_local_type_arguments(
                    &selected.signature,
                    &selected.bindings,
                );
                return Ok(Some(ResolvedOperatorCall::new(
                    ResolvedCall::LocalFunction(Box::new(ResolvedLocalFunctionCall {
                        stmt_id: selected.statement,
                        sig: selected.signature,
                        provided_arg_count: 0,
                        context_args: selected.context_args,
                        receiver: None,
                        type_arguments,
                    })),
                    generic,
                )));
            }
            LocalExtensionSelection::Ambiguous => {
                if let Some(operator_span) = operator_span {
                    self.diags.error(
                        operator_span,
                        format!("overload resolution ambiguity for operator '{name}'"),
                    );
                }
                return Err(());
            }
            LocalExtensionSelection::None => {}
        }
        let member_extension = match site {
            Some(IncDecSite::Expression(expression)) => self
                .member_extension_operator_call(
                    scope,
                    CallArgs {
                        call: expression,
                        args: &[],
                        arg_tys: &[],
                    },
                    recv,
                    name,
                    span,
                )?
                .map(|(_, target)| self.committed_operator_call(expression, target)),
            Some(IncDecSite::Statement(statement)) => {
                self.member_extension_zero_arg_operator(scope, statement, recv, name, span)?
            }
            None => None,
        };
        if member_extension.is_some() {
            return Ok(member_extension);
        }
        self.selected_zero_arg_operator_from_callables(
            scope,
            site,
            recv,
            OperatorCallableKind {
                name,
                kind: crate::libraries::FnKind::Extension,
            },
            diagnostic_spans,
            &callables,
        )
    }

    fn member_extension_zero_arg_operator(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
        recv: Ty,
        name: &str,
        span: Span,
    ) -> Result<Option<ResolvedOperatorCall>, ()> {
        let candidate = match self.member_extension_function(
            scope,
            MemberExtensionFunctionCall {
                extension_receiver: recv,
                result_constraint: CallResultConstraint::direct(None),
                name,
                args: &[],
                arg_tys: &[],
                arg_names: None,
                explicit_type_args: &[],
                trailing_lambda: false,
                inference_bindings: None,
            },
            MemberExtensionSelection::All,
        ) {
            MemberExtensionFunctionSelection::Selected(candidate) => *candidate,
            MemberExtensionFunctionSelection::None(_) => return Ok(None),
            MemberExtensionFunctionSelection::Ambiguous(_) => {
                self.diags.error(
                    span,
                    format!("overload resolution ambiguity for member '{name}'"),
                );
                return Err(());
            }
        };
        if !candidate.visible_params.is_empty() {
            return Ok(None);
        }
        if !candidate.params.is_empty() {
            self.diags.error(
                span,
                format!("krusty: context-parameter operator convention '{name}' is not supported"),
            );
            return Err(());
        }
        if !candidate.is_operator {
            self.diags.error(
                span,
                format!("'operator' modifier is required on '{name}'."),
            );
            return Err(());
        }
        if !self.callable_accessible(
            candidate.visibility,
            candidate.owner,
            candidate.external_identity,
        ) {
            self.reject_function_if_inaccessible(
                &candidate.diagnostic_candidate,
                candidate.owner,
                span,
            );
            return Err(());
        }
        let interface = self
            .resolver()
            .classifier(candidate.owner)
            .is_some_and(|shape| shape.is_interface());
        self.mark_extension_receiver_stmt_used(statement, candidate.dispatch_receiver);
        let dispatch_receiver = self.implicit_receiver_selection(candidate.dispatch_receiver);
        let generic = self
            .zero_arg_operator_generic_facts(&candidate.diagnostic_candidate, &candidate.bindings);
        Ok(Some(ResolvedOperatorCall::new(
            candidate.resolved_call(dispatch_receiver, interface),
            generic,
        )))
    }
}
