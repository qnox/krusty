//! kotlinc's JVM `FirJvmSuspensionPointInsideMutexLockChecker`: a suspension point inside the
//! block of `kotlin.synchronized`, or anywhere inside a `kotlin.concurrent.withLock` call, is an
//! error (`SUSPENSION_POINT_INSIDE_CRITICAL_SECTION`) when a suspend function or a suspend lambda
//! encloses it. A coroutine can resume on another thread, and the monitor or lock must be
//! released by the thread that acquired it.
//!
//! The rule walks a suspend call's enclosing elements outward, as kotlinc's checker does. A
//! suspend function, or a lambda passed to a suspend function type parameter, ends the walk: the
//! call suspends that body. A lambda typed as a suspend function only by an expected type that is
//! not a call's parameter (`val f: suspend () -> Unit = { … }`) does not. An anonymous function is
//! remembered as the argument the next enclosing call receives, so the `synchronized` call it is
//! the `block` of, or any enclosing `withLock` call, marks the critical section. A call
//! inside a lambda passed to another call in `synchronized(lock)`'s own arguments is not in its
//! block. The enclosing calls are resolved only once their statement is, so a suspend call is
//! recorded with its enclosing elements and judged when its outermost statement completes.

use super::*;

/// The suspend calls of the statements being checked, with the enclosing elements each was
/// written in.
#[derive(Default)]
pub(super) struct SuspensionPoints {
    /// Named and anonymous callable bodies, in lexical order with the depth each starts at.
    bodies: Vec<(usize, Enclosing)>,
    pending: Vec<PendingSuspensionPoint>,
    /// A body is checked again on inference revisits; each call reports once.
    reported: crate::fx_hash::HashSet<ExprId>,
}

struct PendingSuspensionPoint {
    call: ExprId,
    /// The enclosing elements, outermost first.
    enclosing: Vec<Enclosing>,
}

#[derive(Clone, Copy)]
enum Enclosing {
    Expression(ExprId),
    Function { suspend: bool },
    Lambda(ExprId),
}

enum SuspensionError {
    OutsideCoroutine,
    NonLocal,
    CriticalSection,
}

enum SuspensionCall<'a> {
    Declaration(&'a ResolvedCall),
    FunctionValue {
        context: &'a [Ty],
        params: &'a [Ty],
        ret: Ty,
    },
}

impl ExprLowering {
    fn suspending_invoke(&self) -> Option<SuspensionCall<'_>> {
        match self {
            Self::Invoke { kind, params, .. } | Self::SafePropertyInvoke { kind, params, .. } => {
                match kind {
                    InvokeKind::Function {
                        context_params,
                        ret,
                        suspend: true,
                    } => Some(SuspensionCall::FunctionValue {
                        context: context_params,
                        params,
                        ret: *ret,
                    }),
                    InvokeKind::Operator { target, .. } if target.suspends() => {
                        Some(SuspensionCall::Declaration(target))
                    }
                    _ => None,
                }
            }
            Self::ReceiverFnInvoke {
                params,
                ret,
                suspend: true,
                ..
            } => Some(SuspensionCall::FunctionValue {
                context: &[],
                params,
                ret: *ret,
            }),
            _ => None,
        }
    }

    pub(crate) fn invokes_suspend(&self) -> bool {
        self.suspending_invoke().is_some()
    }
}

impl SuspensionPoints {
    /// Enter the body of named function `function`; the expressions checked from now on are
    /// written inside it.
    pub(super) fn enter_function(&mut self, expression_depth: usize, function: &FunDecl) {
        self.bodies.push((
            expression_depth,
            Enclosing::Function {
                suspend: function.is_suspend(),
            },
        ));
    }

    pub(super) fn leave_function(&mut self) {
        let body = self.bodies.pop();
        debug_assert!(matches!(body, Some((_, Enclosing::Function { .. }))));
    }

    pub(super) fn enter_lambda(&mut self, expression_depth: usize, lambda: ExprId) {
        self.bodies
            .push((expression_depth, Enclosing::Lambda(lambda)));
    }

    pub(super) fn leave_lambda(&mut self) {
        let body = self.bodies.pop();
        debug_assert!(matches!(body, Some((_, Enclosing::Lambda(_)))));
    }
}

impl Checker<'_> {
    fn selected_suspension_call(&self, expression: ExprId) -> Option<SuspensionCall<'_>> {
        self.expr_lowers
            .get(&expression)
            .and_then(ExprLowering::suspending_invoke)
            .or_else(|| {
                self.resolved_calls
                    .get(&expression)
                    .filter(|target| target.suspends())
                    .map(SuspensionCall::Declaration)
            })
    }

    /// Record `expression` when it calls a suspend function.
    /// Its frame is the innermost of the expressions being checked.
    pub(super) fn record_suspension_point(&mut self, expression: ExprId) {
        if self.discover_anonymous_captures
            || !matches!(
                self.file.expr(expression),
                Expr::Call { .. } | Expr::SafeCall { args: Some(_), .. }
            )
            || self.selected_suspension_call(expression).is_none()
        {
            return;
        }
        let frames = self
            .expectation_frames
            .iter()
            .map(|frame| frame.expression());
        let ancestors = frames.collect::<Vec<_>>();
        let ancestors = &ancestors[..ancestors.len().saturating_sub(1)];
        let points = &self.suspension_points;
        let mut bodies = points.bodies.iter().peekable();
        let mut enclosing = Vec::with_capacity(ancestors.len() + points.bodies.len());
        for (depth, expression) in ancestors.iter().enumerate() {
            while let Some(&(_, body)) = bodies.next_if(|(floor, _)| *floor <= depth) {
                enclosing.push(body);
            }
            enclosing.push(Enclosing::Expression(*expression));
        }
        enclosing.extend(bodies.map(|&(_, body)| body));
        if points
            .pending
            .iter()
            .any(|recorded| recorded.call == expression)
        {
            return;
        }
        self.suspension_points.pending.push(PendingSuspensionPoint {
            call: expression,
            enclosing,
        });
    }

    /// Judge the suspend calls of the statement that has just been checked.
    pub(super) fn report_suspension_points(&mut self) {
        for point in std::mem::take(&mut self.suspension_points.pending) {
            if self.selected_suspension_call(point.call).is_none() {
                continue;
            }
            if self.suspension_points.reported.contains(&point.call) {
                continue;
            }
            if let Some(problem) = self.suspension_context_error(&point.enclosing) {
                self.suspension_points.reported.insert(point.call);
                self.report_suspension_point(point.call, problem);
            } else if self.libraries.rejects_suspension_in_critical_sections()
                && self.inside_critical_section(&point.enclosing)
            {
                self.suspension_points.reported.insert(point.call);
                self.report_suspension_point(point.call, SuspensionError::CriticalSection);
            }
        }
    }

    fn suspension_context_error(&self, enclosing: &[Enclosing]) -> Option<SuspensionError> {
        let mut crossed_boundary = false;
        for element in enclosing.iter().rev() {
            match *element {
                Enclosing::Function { suspend: true } => {
                    return crossed_boundary.then_some(SuspensionError::NonLocal);
                }
                Enclosing::Function { suspend: false } => crossed_boundary = true,
                Enclosing::Lambda(lambda) => {
                    let is_suspend = self.file.suspend_lambdas.contains(&lambda.0)
                        || matches!(
                            self.expr_types[lambda.0 as usize].kind(),
                            TyKind::Fun(signature) if signature.suspend
                        );
                    if is_suspend {
                        return crossed_boundary.then_some(SuspensionError::NonLocal);
                    }
                    crossed_boundary |= self.argument_lambda_inlining.get(&lambda) != Some(&true);
                }
                Enclosing::Expression(_) => {}
            }
        }
        Some(SuspensionError::OutsideCoroutine)
    }

    fn inside_critical_section(&self, enclosing: &[Enclosing]) -> bool {
        let mut argument = None;
        let mut locked = false;
        for element in enclosing.iter().rev() {
            match *element {
                Enclosing::Function { suspend: true } => return locked,
                Enclosing::Function { suspend: false } => {}
                // `suspend { … }` is kotlinc's call of `kotlin.suspend`, whose parameter is a
                // suspend function type.
                Enclosing::Lambda(lambda) if self.file.suspend_lambdas.contains(&lambda.0) => {
                    return locked;
                }
                Enclosing::Lambda(lambda) => argument = Some(lambda),
                Enclosing::Expression(call) => {
                    // A lambda passed to a suspend function type parameter is a suspend body.
                    if argument.is_some_and(|lambda| self.suspend_lambda_argument(call, lambda)) {
                        return locked;
                    }
                    locked |= self.resolved_calls.get(&call).is_some_and(|resolved| {
                        self.locks_critical_section(call, resolved, argument)
                    });
                }
            }
        }
        false
    }

    /// Whether `lambda` is an argument of `call` and typed as a suspend function.
    fn suspend_lambda_argument(&self, call: ExprId, lambda: ExprId) -> bool {
        let arguments = match self.file.expr(call) {
            Expr::Call { args, .. }
            | Expr::SafeCall {
                args: Some(args), ..
            } => args,
            _ => return false,
        };
        arguments.contains(&lambda)
            && matches!(
                self.expr_types[lambda.0 as usize].kind(),
                TyKind::Fun(signature) if signature.suspend
            )
    }

    /// Whether `call` is a `withLock` call, or a `synchronized` call whose `block` is `argument`.
    fn locks_critical_section(
        &self,
        call: ExprId,
        resolved: &ResolvedCall,
        argument: Option<ExprId>,
    ) -> bool {
        let callable = match resolved {
            ResolvedCall::TopLevel(top_level) => &top_level.callable,
            ResolvedCall::Extension(extension) => &extension.callable,
            _ => return false,
        };
        let declared_in = |package: &str| {
            callable.declaration_owner
                == Some(crate::types::SemanticCallableOwner::Package(
                    crate::types::type_name(package),
                ))
        };
        if declared_in("kotlin/concurrent") && callable.name == "withLock" {
            return true;
        }
        let ResolvedCall::TopLevel(top_level) = resolved else {
            return false;
        };
        if !declared_in("kotlin") || callable.name != "synchronized" {
            return false;
        }
        let Some(argument) = argument else {
            return false;
        };
        self.resolved_call_arg_slots
            .get(&call)
            .and_then(|commitment| {
                commitment
                    .argument_bindings
                    .iter()
                    .find(|binding| binding.argument == argument)
            })
            .and_then(|binding| top_level.call_sig.param_names.get(binding.parameter))
            .is_some_and(|name| name == "block")
    }

    fn report_suspension_point(&mut self, call: ExprId, problem: SuspensionError) {
        let span = match self.file.expr(call) {
            Expr::Call { callee, .. } => match self.file.expr(*callee) {
                Expr::Member { name, .. } => self.member_name_span(*callee, name),
                _ => self.span(*callee),
            },
            Expr::SafeCall { name, .. } => self.member_name_span(call, name),
            _ => return,
        };
        let Some(target) = self.selected_suspension_call(call) else {
            return;
        };
        use crate::diag::names;
        let (diagnostic, message) = match problem {
            SuspensionError::OutsideCoroutine => {
                let symbol = match target {
                    SuspensionCall::Declaration(resolved) => {
                        let Some(symbol) = self
                            .suspension_call_display(resolved)
                            .or_else(|| self.declared_callable_name(resolved))
                        else {
                            return;
                        };
                        symbol
                    }
                    SuspensionCall::FunctionValue {
                        context,
                        params,
                        ret,
                    } => {
                        let params = context
                            .iter()
                            .chain(params)
                            .enumerate()
                            .map(|(index, ty)| format!("p{}: {}", index + 1, ty.source_name()))
                            .collect::<Vec<_>>()
                            .join(", ");
                        format!("suspend fun invoke({params}): {}", ret.source_name())
                    }
                };
                (
                    names::ILLEGAL_SUSPEND_FUNCTION_CALL,
                    format!(
                        "Suspend function '{symbol}' can only be called from a coroutine or another suspend function."
                    ),
                )
            }
            SuspensionError::NonLocal => (
                names::NON_LOCAL_SUSPENSION_POINT,
                "Suspension functions can only be called within coroutine body.".to_owned(),
            ),
            SuspensionError::CriticalSection => {
                let name = match target {
                    SuspensionCall::Declaration(resolved) => self.declared_callable_name(resolved),
                    SuspensionCall::FunctionValue { .. } => Some("invoke".to_owned()),
                };
                let Some(name) = name else {
                    return;
                };
                (
                    names::SUSPENSION_POINT_INSIDE_CRITICAL_SECTION,
                    format!("The '{name}' suspension point is inside a critical section."),
                )
            }
        };
        self.diags.error_named(span, diagnostic, message);
    }

    /// Render the declaration selected for the call, with its own parameter types and names.
    fn suspension_call_display(&self, call: &ResolvedCall) -> Option<String> {
        if let Some(declaration) = super::deprecation_usage::call_declaration(call) {
            return super::symbol_display::source_declaration_display(
                self.resolved_index?,
                declaration,
            );
        }
        let external = match call {
            ResolvedCall::Member(call) => call.member.external_identity,
            ResolvedCall::Companion(member) => member.external_identity,
            ResolvedCall::TopLevel(call) => call.callable.external_identity,
            ResolvedCall::Extension(call) => call.callable.external_identity,
            ResolvedCall::MemberExtension {
                external_identity, ..
            } => *external_identity,
            ResolvedCall::LocalFunction(call) => {
                let Stmt::LocalFun(function) = self.file.stmt(call.stmt_id) else {
                    return None;
                };
                let signature = call.sig.generic_sig.clone().unwrap_or_else(|| GenericSig {
                    formals: Vec::new(),
                    formal_bounds: Vec::new(),
                    receiver: None,
                    params: call.sig.params.clone(),
                    ret: call.sig.ret,
                    return_policy: GenericReturnPolicy::Exact,
                });
                return Some(Self::semantic_callable_display(
                    &function.name,
                    &signature,
                    &call.sig.call_sig(),
                    call.context_args.len(),
                    true,
                    false,
                    signature.receiver,
                ));
            }
        };
        let declaration = self.fed_source().external_callable(external?)?;
        let callable = &declaration.callable;
        let receiver = callable
            .generic_sig
            .as_ref()
            .and_then(|signature| signature.receiver)
            .or(callable.source_receiver);
        let signature = callable.generic_sig.as_deref().map_or_else(
            || {
                let parameters = callable
                    .declared_params
                    .as_deref()
                    .unwrap_or(&callable.params);
                let params = parameters
                    .iter()
                    .enumerate()
                    .filter_map(|(slot, &ty)| {
                        (receiver.is_none() || slot != callable.context_count).then_some(ty)
                    })
                    .collect();
                std::borrow::Cow::Owned(GenericSig {
                    formals: Vec::new(),
                    formal_bounds: Vec::new(),
                    receiver,
                    params,
                    ret: callable.declared_ret.unwrap_or(callable.ret),
                    return_policy: GenericReturnPolicy::Exact,
                })
            },
            std::borrow::Cow::Borrowed,
        );
        let call_sig = CallSig {
            param_names: declaration
                .parameter_identities
                .iter()
                .filter_map(|parameter| {
                    use crate::fir::ResolvedParameterIdentity as Identity;
                    match parameter {
                        Identity::Source(name)
                        | Identity::ContextValue {
                            source_name: name, ..
                        } => Some(name.to_string()),
                        Identity::ExtensionReceiver | Identity::SuspendCompletion => None,
                        _ => Some(String::new()),
                    }
                })
                .collect(),
            param_defaults: declaration.default_parameters,
            vararg: callable.vararg_index.is_some(),
            vararg_index: callable.vararg_index,
            ..CallSig::default()
        };
        Some(Self::semantic_callable_display(
            &callable.name,
            &signature,
            &call_sig,
            callable.context_count,
            callable.suspend,
            !callable.reified_type_parameter_ordinals.is_empty(),
            receiver,
        ))
    }

    /// The name the selected declaration declares, which an import alias does not change.
    fn declared_callable_name(&self, resolved: &ResolvedCall) -> Option<String> {
        Some(match resolved {
            ResolvedCall::Member(member) => member.member.name.clone(),
            ResolvedCall::TopLevel(top_level) => top_level.callable.name.clone(),
            ResolvedCall::Companion(member) => member.name.clone(),
            ResolvedCall::Extension(extension) => extension.callable.name.clone(),
            ResolvedCall::MemberExtension { name, .. } => name.clone(),
            ResolvedCall::LocalFunction(local) => match self.file.stmt(local.stmt_id) {
                Stmt::LocalFun(function) => function.name.clone(),
                _ => return None,
            },
        })
    }
}
