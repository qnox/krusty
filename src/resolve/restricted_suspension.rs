//! kotlinc's `FirSuspendCallChecker` rule for `@RestrictsSuspension` scopes
//! (`ILLEGAL_RESTRICTED_SUSPENDING_FUNCTION_CALL`).
//!
//! A receiver is restricted when its classifier or a supertype of it is annotated, or an upper
//! bound of its type parameter is. A suspend call may use a restricted value as a receiver only
//! when it is a receiver of the enclosing suspend function or lambda itself. When that body has a
//! restricted extension or context receiver, every suspend call in it has to go through it: as the
//! dispatch receiver, or as a receiver the callee declares with a restricted type.
//!
//! Like the critical-section rule, a call is recorded where it is checked, with the receivers in
//! scope, and judged when its outermost statement completes, which is when the enclosing lambdas
//! have their types.

mod desugared_calls;

use super::context_argument_selection::selected_context_binding;
use super::*;

/// Which value a receiver is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ReceiverValue {
    /// The receiver a declaration or lambda introduces.
    Declared(ReceiverDeclarationRole),
    /// An enclosing class's `this`.
    Class(TypeName),
    /// Any other expression.
    Other,
}

struct CallReceiver {
    value: ReceiverValue,
    ty: Ty,
    /// The type the callee declares for it; `None` for a dispatch receiver.
    declared: Option<Ty>,
}

/// What the rule needs of one suspend call, recorded in the scope it is written in.
pub(super) struct RestrictedUse {
    receivers: Vec<CallReceiver>,
    /// The implicit receivers in scope, nearest first.
    tower: Vec<(ReceiverValue, Ty)>,
}

/// The receivers a named function declares, by the spans that identify them.
#[derive(Clone, Default)]
pub(super) struct DeclaredReceivers {
    extension: Option<Span>,
    /// The context parameters, by the span of their type (their receiver role) and of their
    /// declaration (what a binding of their value records).
    context: Vec<(Span, Span)>,
    /// Whether the function is a local one, which takes no dispatch receiver of its own.
    local: bool,
}

impl DeclaredReceivers {
    pub(super) fn of(function: &FunDecl) -> Self {
        Self {
            extension: function.receiver.as_ref().map(|receiver| receiver.span),
            context: function
                .params
                .iter()
                .take(function.context_count)
                .map(|parameter| (parameter.ty.span, parameter.span))
                .collect(),
            local: false,
        }
    }

    pub(super) fn local(function: &FunDecl) -> Self {
        Self {
            local: true,
            ..Self::of(function)
        }
    }

    pub(super) fn context(&self) -> impl Iterator<Item = &(Span, Span)> {
        self.context.iter()
    }

    fn declares(&self, role: ReceiverDeclarationRole) -> bool {
        match role {
            ReceiverDeclarationRole::Extension(span) => self.extension == Some(span),
            ReceiverDeclarationRole::ContextParameter(span) => {
                self.context.iter().any(|(declared, _)| *declared == span)
            }
            ReceiverDeclarationRole::Lambda { .. } | ReceiverDeclarationRole::EnclosingClass(_) => {
                false
            }
        }
    }
}

/// The suspend function or lambda a call suspends.
pub(super) enum SuspendBody<'a> {
    Function(&'a DeclaredReceivers),
    Lambda(Span),
}

/// The value a call names as its receiver.
#[derive(Clone)]
enum Operand {
    /// The value an expression reads, and its type.
    Written(ExprId, Ty),
    /// A value the statement holds itself, which no declaration introduces: the target a compound
    /// assignment or an increment saved, or a loop's iterator.
    Held(Ty),
}

/// The receivers of a call, as the selection that resolved it recorded them.
struct CalleeShape {
    /// Whether an explicit receiver is the extension receiver, and its declared type.
    extension: Option<Ty>,
    /// The context parameters filled from scope, with the callee's declared type where its
    /// selection records one.
    context: Vec<(ResolvedContextArgument, Option<Ty>)>,
    /// The member extension's dispatch receiver.
    dispatch: Option<ImplicitReceiverSelection>,
}

impl Checker<'_> {
    /// The receivers of `expression` when it is a suspend call, as this rule reads them.
    pub(super) fn restricted_use(
        &self,
        scope: &CheckerScope<'_>,
        expression: ExprId,
    ) -> Option<RestrictedUse> {
        let explicit = match self.file.expr(expression) {
            Expr::Call { callee, .. } => match self.expr_lowers.get(&expression) {
                // `value()` calls `invoke` on the value, whatever the value is read through.
                Some(ExprLowering::Invoke {
                    receiver,
                    kind: InvokeKind::Operator { .. },
                    ..
                }) => Some(*receiver),
                _ => match self.file.expr(*callee) {
                    Expr::Member { receiver, .. } => Some(*receiver),
                    _ => None,
                },
            },
            Expr::SafeCall {
                receiver,
                args: Some(_),
                ..
            } => Some(*receiver),
            // The receiver of an operator convention is the operand it is selected on.
            Expr::Binary { lhs: operand, .. }
            | Expr::RangeTo { lo: operand, .. }
            | Expr::Unary { operand, .. }
            | Expr::Index { array: operand, .. }
            | Expr::IncDec {
                target: operand, ..
            } => Some(*operand),
            _ => return None,
        };
        let explicit = explicit.map(|receiver| match self.file.expr(expression) {
            // `a[i] += v` reads `get` on the array and indices it saved.
            Expr::Index { .. }
                if self
                    .file
                    .compound_assignment_read_spans
                    .contains_key(&expression.0) =>
            {
                Operand::Held(self.expr_types[receiver.0 as usize])
            }
            _ => {
                // An invoked property names a callee that has no value type of its own; the
                // selection records the type of the value it reads.
                let ty = match self.expr_lowers.get(&expression) {
                    Some(ExprLowering::Invoke {
                        kind: InvokeKind::Operator { receiver_ty, .. },
                        ..
                    }) => *receiver_ty,
                    _ => self.expr_types[receiver.0 as usize],
                };
                Operand::Written(receiver, ty)
            }
        });
        let shape = self.suspend_callee_shape(expression)?;
        let callee = match self.file.expr(expression) {
            Expr::Call { callee, .. } => Some(*callee),
            _ => None,
        };
        let implicit = std::iter::once(expression)
            .chain(callee)
            .find_map(|at| self.implicit_receiver_selections.get(&at))
            .cloned();
        Some(self.restricted_call(scope, explicit, implicit, shape))
    }

    /// The receivers in scope and the ones a call of `shape` takes.
    fn restricted_call(
        &self,
        scope: &CheckerScope<'_>,
        explicit: Option<Operand>,
        implicit: Option<ImplicitReceiverSelection>,
        shape: CalleeShape,
    ) -> RestrictedUse {
        let tower = self.implicit_receivers(scope);
        let value = |selection: &ImplicitReceiverSelection| {
            tower
                .get(selection.receiver_depth)
                .map_or(ReceiverValue::Other, |receiver| {
                    self.receiver_value(receiver)
                })
        };
        let mut receivers = Vec::new();
        match explicit {
            Some(Operand::Written(receiver, ty)) => {
                // Only a bound receiver reference (`this` / `this@label`) reads a receiver directly.
                // A bare property name (including backticked `` `this` ``) also records the receiver
                // it is read on, which is not the value the call is made on.
                let value = match self.read_flow_roots.get(&receiver) {
                    Some(scope::PathRoot::Receiver(identity)) => tower
                        .iter()
                        .find(|candidate| candidate.identity == *identity)
                        .map_or(ReceiverValue::Other, |candidate| {
                            self.receiver_value(candidate)
                        }),
                    Some(scope::PathRoot::Value(identity)) => {
                        self.bound_context_value(scope, receiver, *identity)
                    }
                    _ => ReceiverValue::Other,
                };
                receivers.push(CallReceiver {
                    value,
                    ty,
                    declared: shape.extension,
                });
            }
            Some(Operand::Held(ty)) => receivers.push(CallReceiver {
                value: ReceiverValue::Other,
                ty,
                declared: shape.extension,
            }),
            None => {
                if let Some(selection) = &implicit {
                    receivers.push(CallReceiver {
                        value: value(selection),
                        ty: selection.ty,
                        declared: shape.extension,
                    });
                }
            }
        }
        if let Some(selection) = &shape.dispatch {
            receivers.push(CallReceiver {
                value: value(selection),
                ty: selection.ty,
                declared: None,
            });
        }
        for (argument, declared) in &shape.context {
            let (value, ty) = match argument {
                ResolvedContextArgument::ImplicitReceiver(selection) => {
                    (value(selection), selection.ty)
                }
                ResolvedContextArgument::Binding {
                    name,
                    flow_identity,
                    ..
                } => {
                    let selected = flow_identity
                        .and_then(|identity| selected_context_binding(scope, name, identity));
                    let Some((binding, _)) = selected else {
                        continue;
                    };
                    (self.bound_value(&binding), binding.ty)
                }
            };
            receivers.push(CallReceiver {
                value,
                ty,
                declared: Some(declared.unwrap_or(ty)),
            });
        }
        let mut tower = tower
            .iter()
            .map(|receiver| (self.receiver_value(receiver), receiver.ty))
            .collect::<Vec<_>>();
        // A named context parameter takes no receiver rung of its own.
        for (role, declaration) in self.suspension_points.declared_context_parameters() {
            let value = ReceiverValue::Declared(ReceiverDeclarationRole::ContextParameter(*role));
            if tower.iter().all(|(listed, _)| *listed != value) {
                if let Some(ty) = self.context_parameter_type(scope, *declaration) {
                    tower.push((value, ty));
                }
            }
        }
        RestrictedUse { receivers, tower }
    }

    fn receiver_value(&self, receiver: &ImplicitReceiver) -> ReceiverValue {
        match receiver.receiver_role {
            Some(ReceiverDeclarationRole::EnclosingClass(owner)) => ReceiverValue::Class(owner),
            Some(role) => ReceiverValue::Declared(role),
            None => match (
                self.class_receiver_classifier(receiver),
                receiver.ty.obj_internal(),
            ) {
                (Some(_), Some(owner)) => ReceiverValue::Class(owner),
                _ => ReceiverValue::Other,
            },
        }
    }

    /// The value a binding holds, which is a context parameter only when it declares one.
    fn bound_value(&self, binding: &Local) -> ReceiverValue {
        let Some(declaration) = self.parameter_declaration(binding) else {
            return ReceiverValue::Other;
        };
        self.suspension_points
            .declared_context_parameters()
            .find(|(_, declared)| *declared == declaration)
            .map_or(ReceiverValue::Other, |(role, _)| {
                ReceiverValue::Declared(ReceiverDeclarationRole::ContextParameter(*role))
            })
    }

    /// The value a written binding reads.
    fn bound_context_value(
        &self,
        scope: &CheckerScope<'_>,
        receiver: ExprId,
        flow_identity: u32,
    ) -> ReceiverValue {
        let Expr::Name(name) = self.file.expr(receiver) else {
            return ReceiverValue::Other;
        };
        selected_context_binding(scope, name, flow_identity)
            .map_or(ReceiverValue::Other, |(binding, _)| {
                self.bound_value(&binding)
            })
    }

    /// The receivers the selected callee declares, when `expression` suspends.
    fn suspend_callee_shape(&self, expression: ExprId) -> Option<CalleeShape> {
        if let Some(resolved) = self.resolved_calls.get(&expression) {
            return self.resolved_callee_shape(Some(expression), resolved);
        }
        let operator = SyntheticOperatorCall::ALL.iter().find_map(|&convention| {
            self.resolved_operator_calls
                .get(&(expression, convention))
                .filter(|selected| selected.suspends())
        });
        if let Some(selected) = operator {
            return self.resolved_callee_shape(Some(expression), selected);
        }
        let mut shape = CalleeShape {
            extension: None,
            context: Vec::new(),
            dispatch: None,
        };
        match self.expr_lowers.get(&expression)? {
            ExprLowering::ReceiverFnInvoke {
                suspend: true,
                params,
                context_count,
                ..
            } => {
                shape.extension = params.get(*context_count).copied();
                if let Some(arguments) = self.context_args.get(&expression) {
                    shape.context = arguments
                        .iter()
                        .cloned()
                        .zip(params.iter().copied().map(Some))
                        .collect();
                }
                Some(shape)
            }
            ExprLowering::Invoke {
                receiver,
                kind:
                    InvokeKind::Function {
                        suspend: true,
                        context_params,
                        ..
                    },
                ..
            } => {
                // kotlinc does not judge a receiver function value invoked with its receiver
                // passed as an argument (`block(scope)`).
                let takes_receiver = matches!(
                    self.expr_types.get(receiver.0 as usize).map(|ty| ty.kind()),
                    Some(TyKind::Fun(signature)) if signature.has_receiver
                );
                if takes_receiver {
                    return None;
                }
                if let Some(arguments) = self.context_args.get(&expression) {
                    shape.context = arguments
                        .iter()
                        .cloned()
                        .zip(context_params.iter().copied().map(Some))
                        .collect();
                }
                Some(shape)
            }
            ExprLowering::Invoke {
                kind: InvokeKind::Operator { target, .. },
                ..
            } => self.resolved_callee_shape(Some(expression), target),
            _ => None,
        }
    }

    /// The receivers the already selected callee `resolved` declares, when it suspends.
    fn resolved_callee_shape(
        &self,
        expression: Option<ExprId>,
        resolved: &ResolvedCall,
    ) -> Option<CalleeShape> {
        let filled = |context: &[Option<ResolvedContextArgument>], declared: &[Ty]| {
            context
                .iter()
                .enumerate()
                .filter_map(|(index, argument)| {
                    let argument = argument.clone()?;
                    Some((argument, declared.get(index).copied()))
                })
                .collect::<Vec<_>>()
        };
        let mut shape = CalleeShape {
            extension: None,
            context: Vec::new(),
            dispatch: None,
        };
        if !resolved.suspends() {
            return None;
        }
        match resolved {
            ResolvedCall::Member(_) | ResolvedCall::Companion(_) => {}
            ResolvedCall::TopLevel(call) => {
                shape.context = filled(&call.context_args, &call.callable.params);
            }
            ResolvedCall::Extension(call) => {
                shape.extension = Some(call.receiver);
                shape.context = filled(&call.context_args, &call.callable.params);
            }
            ResolvedCall::MemberExtension {
                dispatch_receiver,
                extension_receiver,
                context_args,
                params,
                ..
            } => {
                shape.dispatch = Some(dispatch_receiver.clone());
                shape.extension = Some(*extension_receiver);
                shape.context = filled(context_args, params);
            }
            // A local extension function declares the receiver it was selected with.
            ResolvedCall::LocalFunction(local) => {
                if matches!(self.file.stmt(local.stmt_id), Stmt::LocalFun(f) if f.receiver.is_some())
                {
                    shape.extension = match self.stmt_lowers.get(&local.stmt_id) {
                        Some(StmtLowering::LocalFunction(info)) => info.receiver,
                        _ => None,
                    };
                }
            }
        }
        if let Some(arguments) = expression.and_then(|at| self.context_args.get(&at)) {
            shape
                .context
                .extend(arguments.iter().map(|argument| (argument.clone(), None)));
        }
        Some(shape)
    }

    /// Whether a suspend call recorded as `used` is one a restricted scope forbids, given the
    /// body it suspends.
    pub(super) fn breaks_restricted_suspension(
        &self,
        used: &RestrictedUse,
        body: SuspendBody<'_>,
    ) -> bool {
        let belongs = |value: ReceiverValue| match (value, &body) {
            (ReceiverValue::Declared(role), SuspendBody::Function(declared)) => {
                declared.declares(role)
            }
            (
                ReceiverValue::Declared(ReceiverDeclarationRole::Lambda { expression, .. }),
                SuspendBody::Lambda(lambda),
            ) => expression == *lambda,
            _ => false,
        };
        // The innermost class's `this` is a member function's dispatch receiver.
        let dispatch = match body {
            SuspendBody::Function(declared) if !declared.local => used
                .tower
                .iter()
                .map(|(value, _)| *value)
                .find(|value| matches!(value, ReceiverValue::Class(_))),
            SuspendBody::Function(_) | SuspendBody::Lambda(_) => None,
        };
        let foreign = used.receivers.iter().any(|receiver| {
            self.restricts_suspension(receiver.ty)
                && !belongs(receiver.value)
                && dispatch != Some(receiver.value)
        });
        if foreign {
            return true;
        }
        let restricted = used
            .tower
            .iter()
            .filter(|(value, ty)| belongs(*value) && self.restricts_suspension(*ty))
            .map(|(value, _)| *value)
            .collect::<Vec<_>>();
        let &[scope_value] = restricted.as_slice() else {
            return !restricted.is_empty();
        };
        !used.receivers.iter().any(|receiver| {
            receiver.value == scope_value
                && receiver
                    .declared
                    .is_none_or(|declared| self.restricts_suspension(declared))
        })
    }

    fn restricts_suspension(&self, ty: Ty) -> bool {
        let marker = type_name("kotlin/coroutines/RestrictsSuspension");
        let mut pending = vec![ty];
        let mut seen = crate::fx_hash::HashSet::default();
        while let Some(ty) = pending.pop() {
            let ty = ty.non_null();
            if !seen.insert(ty) {
                continue;
            }
            // The bounds of a type parameter are not among its projected supertypes.
            if let TyKind::TyParam(name, bound) | TyKind::Var(name, bound) = ty.kind() {
                pending.push(bound);
                pending.extend(self.declared_tparam_bounds(&name));
                continue;
            }
            if let TyKind::Obj(classifier, _) = ty.kind() {
                if self
                    .applied_annotations
                    .classifier_has_annotation(classifier, marker)
                    || self.with_classifier_applied_annotations(classifier, |annotations| {
                        annotations
                            .iter()
                            .any(|annotation| annotation.annotation == marker)
                    })
                {
                    return true;
                }
            }
            let source = self.fed_source();
            pending.extend(crate::symbol_resolver::direct_supertypes(&source, ty));
        }
        false
    }
}
