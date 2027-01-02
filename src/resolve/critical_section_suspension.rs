//! The rules judged per suspend call once its outermost statement completes: the restricted
//! suspension scope ([`super::restricted_suspension`]) and, on the JVM, the critical section.
//!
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

use super::restricted_suspension::{DeclaredReceivers, RestrictedUse, SuspendBody};
use super::*;
use crate::diag::{DiagnosticName, Span};

/// The suspend calls of the statements being checked, with the enclosing elements each was
/// written in.
#[derive(Default)]
pub(super) struct SuspensionPoints {
    /// Every function body being checked, innermost last.
    functions: Vec<CheckedFunction>,
    pending: Vec<PendingSuspensionPoint>,
    /// A body is checked again on inference revisits; each call reports once.
    reported: crate::fx_hash::HashSet<SuspensionSite>,
}

struct CheckedFunction {
    /// The expression depth its body starts at.
    floor: usize,
    suspend: bool,
    receivers: DeclaredReceivers,
}

struct PendingSuspensionPoint {
    site: SuspensionSite,
    /// The enclosing elements, outermost first.
    enclosing: Vec<Enclosing>,
    /// The declared receivers of the functions among them, in the same order.
    functions: Vec<DeclaredReceivers>,
    restricted: RestrictedUse,
}

/// Where a judged call is written.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum SuspensionSite {
    Expression(ExprId),
    /// A call a form makes without an expression of its own, at the span that reports it:
    /// `a[i] = v`, `a *= v`, `a++`, a loop's iteration or a range membership test.
    Desugared(Span),
}

#[derive(Clone, Copy)]
enum Enclosing {
    Expression(ExprId),
    Function { suspend: bool },
}

impl SuspensionPoints {
    /// Enter the body of named function `function`; the expressions checked from now on are
    /// written inside it.
    pub(super) fn enter_function(&mut self, expression_depth: usize, function: &FunDecl) {
        self.functions.push(CheckedFunction {
            floor: expression_depth,
            suspend: function.is_suspend(),
            receivers: DeclaredReceivers::of(function),
        });
    }

    /// [`Self::enter_function`] for a local function.
    pub(super) fn enter_local_function(&mut self, expression_depth: usize, function: &FunDecl) {
        self.functions.push(CheckedFunction {
            floor: expression_depth,
            suspend: function.is_suspend(),
            receivers: DeclaredReceivers::local(function),
        });
    }

    /// The context parameters of the enclosing functions, by role and declaration span, innermost
    /// first.
    pub(super) fn declared_context_parameters(&self) -> impl Iterator<Item = &(Span, Span)> {
        self.functions
            .iter()
            .rev()
            .flat_map(|function| function.receivers.context())
    }

    pub(super) fn leave_function(&mut self) {
        self.functions.pop();
    }
}

impl Checker<'_> {
    /// Record `expression` when it calls a suspend function. Its frame is the innermost of the
    /// expressions being checked.
    pub(super) fn record_suspension_point(&mut self, scope: &CheckerScope<'_>, expression: ExprId) {
        if self.discover_anonymous_captures {
            return;
        }
        if matches!(self.file.expr(expression), Expr::InRange { .. }) {
            for (span, restricted) in self.restricted_membership_uses(scope, expression) {
                let outer = self
                    .conditional_flow
                    .expectation_frames
                    .len()
                    .saturating_sub(1);
                self.record_pending(SuspensionSite::Desugared(span), outer, restricted);
            }
            return;
        }
        let Some(restricted) = self.restricted_use(scope, expression) else {
            return;
        };
        if self
            .suspension_points
            .pending
            .iter()
            .any(|recorded| recorded.site == SuspensionSite::Expression(expression))
        {
            return;
        }
        // Its frame is the innermost of the expressions being checked.
        let outer = self
            .conditional_flow
            .expectation_frames
            .len()
            .saturating_sub(1);
        self.record_pending(SuspensionSite::Expression(expression), outer, restricted);
    }

    /// Record the suspend calls a statement form makes itself.
    pub(super) fn record_statement_suspension_points(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
    ) {
        if self.discover_anonymous_captures {
            return;
        }
        for (span, restricted) in self.restricted_statement_uses(scope, statement) {
            let outer = self.conditional_flow.expectation_frames.len();
            self.record_pending(SuspensionSite::Desugared(span), outer, restricted);
        }
    }

    /// Record the `componentN` of a positional `_` entry, which nothing else keeps.
    pub(super) fn record_skipped_component_suspension(
        &mut self,
        scope: &CheckerScope<'_>,
        span: Span,
        held: Ty,
        component: &ResolvedOperatorCall,
    ) {
        if self.discover_anonymous_captures {
            return;
        }
        for (span, restricted) in self.skipped_component_uses(scope, span, held, component) {
            let outer = self.conditional_flow.expectation_frames.len();
            self.record_pending(SuspensionSite::Desugared(span), outer, restricted);
        }
    }

    /// Keep a call with the `outer` expressions and the functions it is written in.
    fn record_pending(&mut self, site: SuspensionSite, outer: usize, restricted: RestrictedUse) {
        let ancestors = self.conditional_flow.expectation_frames[..outer]
            .iter()
            .map(|frame| frame.expression())
            .collect::<Vec<_>>();
        let points = &self.suspension_points;
        let mut functions = points.functions.iter().peekable();
        let mut enclosing = Vec::with_capacity(ancestors.len() + points.functions.len());
        for (depth, expression) in ancestors.iter().enumerate() {
            while let Some(function) = functions.next_if(|function| function.floor <= depth) {
                enclosing.push(Enclosing::Function {
                    suspend: function.suspend,
                });
            }
            // A lambda is not an expression frame of its own: its root body is.
            if let Some(lambda) = self.lambda_returns.active_lambda_of_body(*expression) {
                enclosing.push(Enclosing::Expression(lambda));
            }
            enclosing.push(Enclosing::Expression(*expression));
        }
        enclosing.extend(functions.map(|function| Enclosing::Function {
            suspend: function.suspend,
        }));
        let declared = points
            .functions
            .iter()
            .map(|function| function.receivers.clone())
            .collect();
        self.suspension_points.pending.push(PendingSuspensionPoint {
            site,
            enclosing,
            functions: declared,
            restricted,
        });
    }

    /// Judge the suspend calls of the statement that has just been checked.
    pub(super) fn report_suspension_points(&mut self) {
        for point in std::mem::take(&mut self.suspension_points.pending) {
            if self.suspension_points.reported.contains(&point.site) {
                continue;
            }
            let restricted = self
                .suspend_body(&point)
                .is_some_and(|body| self.breaks_restricted_suspension(&point.restricted, body));
            if restricted {
                self.suspension_points.reported.insert(point.site);
                self.report_suspension_point(
                    point.site,
                    crate::diag::names::ILLEGAL_RESTRICTED_SUSPENDING_FUNCTION_CALL,
                );
            }
            let SuspensionSite::Expression(call) = point.site else {
                continue;
            };
            if self.libraries.rejects_suspension_in_critical_sections()
                && self
                    .resolved_calls
                    .get(&call)
                    .is_some_and(ResolvedCall::suspends)
                && self.inside_critical_section(&point.enclosing)
            {
                self.suspension_points.reported.insert(point.site);
                self.report_suspension_point(
                    point.site,
                    crate::diag::names::SUSPENSION_POINT_INSIDE_CRITICAL_SECTION,
                );
            }
        }
    }

    /// The innermost suspend function or suspend lambda enclosing a recorded call.
    fn suspend_body<'p>(&self, point: &'p PendingSuspensionPoint) -> Option<SuspendBody<'p>> {
        let mut functions = point.functions.iter().rev();
        for element in point.enclosing.iter().rev() {
            match *element {
                Enclosing::Function { suspend } => {
                    let declared = functions.next()?;
                    if suspend {
                        return Some(SuspendBody::Function(declared));
                    }
                }
                Enclosing::Expression(lambda)
                    if self.file.suspend_lambdas.contains(&lambda.0)
                        || (matches!(self.file.expr(lambda), Expr::Lambda { .. })
                            && matches!(
                                self.expr_types[lambda.0 as usize].kind(),
                                TyKind::Fun(signature) if signature.suspend
                            )) =>
                {
                    return Some(SuspendBody::Lambda(self.span(lambda)));
                }
                Enclosing::Expression(_) => {}
            }
        }
        None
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
                Enclosing::Expression(lambda) if self.file.suspend_lambdas.contains(&lambda.0) => {
                    return locked;
                }
                Enclosing::Expression(lambda)
                    if matches!(self.file.expr(lambda), Expr::Lambda { .. }) =>
                {
                    argument = Some(lambda);
                }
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

    fn report_suspension_point(&mut self, site: SuspensionSite, rule: DiagnosticName) {
        let span = match site {
            SuspensionSite::Desugared(span) => span,
            SuspensionSite::Expression(call) => match self.suspension_call_span(call) {
                Some(span) => span,
                None => return,
            },
        };
        let message = if rule == crate::diag::names::SUSPENSION_POINT_INSIDE_CRITICAL_SECTION {
            let Some(name) = self
                .resolved_calls
                .get(match &site {
                    SuspensionSite::Expression(call) => call,
                    SuspensionSite::Desugared(_) => return,
                })
                .and_then(|resolved| self.declared_callable_name(resolved))
            else {
                return;
            };
            format!("The '{name}' suspension point is inside a critical section.")
        } else {
            "restricted suspending functions can invoke member or extension suspending functions \
             only on their restricted coroutine scope."
                .to_string()
        };
        self.diags.error_named(span, rule, message);
    }

    /// Where the call `call` is reported.
    fn suspension_call_span(&self, call: ExprId) -> Option<Span> {
        // An operator convention is reported at its operator, a call at what names the callee.
        let operator = self.file.operator_token_spans.get(&call.0).copied();
        let compound_read = self.file.compound_assignment_read_spans.get(&call.0);
        Some(match self.file.expr(call) {
            _ if operator.is_some() => operator.expect("checked above"),
            // The `get` of `a[i] += v` is reported on the whole access.
            Expr::Index { .. } if compound_read.is_some() => *compound_read.expect("checked above"),
            Expr::Binary { operator_span, .. } => *operator_span,
            Expr::Unary { .. }
            | Expr::RangeTo { .. }
            | Expr::Index { .. }
            | Expr::IncDec { prefix: true, .. } => self.span(call),
            // A postfix `++` or `--` closes its expression.
            Expr::IncDec { prefix: false, .. } => increment_operator_span(self.span(call), false),
            Expr::Call { callee, .. } => match self.file.expr(*callee) {
                Expr::Member { name, .. } => self.member_name_span(*callee, name),
                _ => self.span(*callee),
            },
            Expr::SafeCall { name, .. } => self.member_name_span(call, name),
            _ => return None,
        })
    }

    /// The name the selected declaration declares, which an import alias does not change.
    fn declared_callable_name(&self, resolved: &ResolvedCall) -> Option<String> {
        Some(match resolved {
            ResolvedCall::Member(member) => member.member.name.clone(),
            ResolvedCall::TopLevel(top_level) => top_level.callable.name.to_string(),
            ResolvedCall::Companion(member) => member.name.clone(),
            ResolvedCall::Extension(extension) => extension.callable.name.to_string(),
            ResolvedCall::MemberExtension { name, .. } => name.clone(),
            ResolvedCall::LocalFunction(local) => match self.file.stmt(local.stmt_id) {
                Stmt::LocalFun(function) => function.name.clone(),
                _ => return None,
            },
        })
    }
}

/// The `++` or `--` of an increment written over `whole`, which opens or closes it.
pub(super) fn increment_operator_span(whole: Span, prefix: bool) -> Span {
    if prefix {
        Span::new(whole.lo, whole.lo + 2)
    } else {
        Span::new(whole.hi.saturating_sub(2), whole.hi)
    }
}
