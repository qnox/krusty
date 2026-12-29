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
    context: Vec<(Span, String)>,
}

impl DeclaredReceivers {
    pub(super) fn of(function: &FunDecl) -> Self {
        Self {
            extension: function.receiver.as_ref().map(|receiver| receiver.span),
            context: function
                .params
                .iter()
                .take(function.context_count)
                .map(|parameter| (parameter.ty.span, parameter.name.clone()))
                .collect(),
        }
    }

    pub(super) fn context(&self) -> impl Iterator<Item = &(Span, String)> {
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
            Expr::Call { callee, .. } => match self.file.expr(*callee) {
                Expr::Member { receiver, .. } => Some(*receiver),
                _ => None,
            },
            Expr::SafeCall {
                receiver,
                args: Some(_),
                ..
            } => Some(*receiver),
            _ => return None,
        };
        let shape = self.suspend_callee_shape(expression)?;
        let tower = self.implicit_receivers(scope);
        let value = |selection: &ImplicitReceiverSelection| {
            tower
                .get(selection.receiver_depth)
                .map_or(ReceiverValue::Other, |receiver| {
                    self.receiver_value(receiver)
                })
        };
        let mut receivers = Vec::new();
        if let Some(receiver) = explicit {
            if let Some(&ty) = self.expr_types.get(receiver.0 as usize) {
                let value = match self.implicit_receiver_selections.get(&receiver) {
                    Some(selection) => value(selection),
                    None => self.named_context_value(scope, receiver),
                };
                receivers.push(CallReceiver {
                    value,
                    ty,
                    declared: shape.extension,
                });
            }
        }
        if let Some(selection) = &shape.dispatch {
            receivers.push(CallReceiver {
                value: value(selection),
                ty: selection.ty,
                declared: None,
            });
        }
        let callee = match self.file.expr(expression) {
            Expr::Call { callee, .. } => Some(*callee),
            _ => None,
        };
        let implicit = std::iter::once(expression)
            .chain(callee)
            .find_map(|at| self.implicit_receiver_selections.get(&at));
        if let (None, Some(selection)) = (explicit, implicit) {
            receivers.push(CallReceiver {
                value: value(selection),
                ty: selection.ty,
                declared: shape.extension,
            });
        }
        for (argument, declared) in &shape.context {
            let (value, ty) = match argument {
                ResolvedContextArgument::ImplicitReceiver(selection) => {
                    (value(selection), selection.ty)
                }
                ResolvedContextArgument::Binding { name, .. } => {
                    let Some(binding) = self.context_parameter(scope, name) else {
                        continue;
                    };
                    (self.context_parameter_value(name), binding.ty)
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
        for (span, name) in self.suspension_points.declared_context_parameters() {
            let value = ReceiverValue::Declared(ReceiverDeclarationRole::ContextParameter(*span));
            if tower.iter().all(|(listed, _)| *listed != value) {
                if let Some(binding) = self.context_parameter(scope, name) {
                    tower.push((value, binding.ty));
                }
            }
        }
        Some(RestrictedUse { receivers, tower })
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

    /// The context parameter `name` reaches, past any local that shadows its name.
    fn context_parameter(&self, scope: &CheckerScope<'_>, name: &str) -> Option<Local> {
        scope.ancestors().find_map(|rung| {
            rung.own_binding(name, Ns::Value)?
                .value()
                .filter(|binding| binding.is_context_parameter)
        })
    }

    /// The value of the context parameter declared as `name`.
    fn context_parameter_value(&self, name: &str) -> ReceiverValue {
        self.suspension_points
            .declared_context_parameters()
            .find(|(_, declared)| declared == name)
            .map_or(ReceiverValue::Other, |(span, _)| {
                ReceiverValue::Declared(ReceiverDeclarationRole::ContextParameter(*span))
            })
    }

    /// The value a written receiver reads, which is a context parameter only when its name
    /// binds to one here.
    fn named_context_value(&self, scope: &CheckerScope<'_>, receiver: ExprId) -> ReceiverValue {
        match self.file.expr(receiver) {
            Expr::Name(name)
                if self
                    .lookup(scope, name)
                    .is_some_and(|binding| binding.is_context_parameter) =>
            {
                self.context_parameter_value(name)
            }
            _ => ReceiverValue::Other,
        }
    }

    /// The receivers the selected callee declares, when `expression` suspends.
    fn suspend_callee_shape(&self, expression: ExprId) -> Option<CalleeShape> {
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
        if let Some(resolved) = self.resolved_calls.get(&expression) {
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
            if let Some(arguments) = self.context_args.get(&expression) {
                shape
                    .context
                    .extend(arguments.iter().map(|argument| (argument.clone(), None)));
            }
            return Some(shape);
        }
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
            _ => None,
        }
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
        // The innermost class's `this` is a function's dispatch receiver.
        let dispatch = match body {
            SuspendBody::Function(_) => used
                .tower
                .iter()
                .map(|(value, _)| *value)
                .find(|value| matches!(value, ReceiverValue::Class(_))),
            SuspendBody::Lambda(_) => None,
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
