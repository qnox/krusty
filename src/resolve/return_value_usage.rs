//! Unused return values: kotlinc's `FirUnusedReturnValueChecker`.
//!
//! An expression whose value is discarded (a statement, or the result of a block whose value
//! nobody reads) that calls a callable or reads a property whose return value must be used reports
//! `Unused return value of '<name>'.` at the written name. What must be used is the status the
//! selected declaration carries: a dependency's recorded status, or for this compilation's own
//! declaration the one resolved from its annotations, its enclosing scopes and the checker mode
//! ([`super::return_value_status`]).
//!
//! A discarded value of a type nobody can use (`Unit`, `Nothing`, an erroneous type, a non-null
//! `java.lang.Void`) is never reported. The value of `!!`, of a safe call, of an elvis expression
//! and of a cast is discarded with the operand it wraps, so the callable inside is checked.

use super::*;
use crate::contracts::{Effect, ParamRef};
use crate::features::ReturnValueCheckerMode;
use crate::types::ReturnValueStatus;

/// The callable or property a discarded expression selected, with the status it carries.
struct Discarded {
    name: String,
    status: ReturnValueStatus,
    span: Span,
}

impl Checker<'_> {
    /// Called once `expression` is typed, under the policies its own annotations opened: remember
    /// that it suppresses the report, and report it when its value is discarded.
    pub(super) fn finish_return_value_check(&mut self, expression: ExprId, ty: Ty) {
        if self.file.language.return_value_checker == ReturnValueCheckerMode::Disabled {
            return;
        }
        if self.suppresses_diagnostic("RETURN_VALUE_NOT_USED") {
            self.return_value_suppressed.insert(expression);
        }
        if self.discarded_exprs.contains(&expression) {
            self.check_unused_return_value(expression, ty, None);
        }
    }

    /// Report the unused return values of the discarded expression `expression`, whose type is
    /// `ty`. An operand of a wrapper keeps the suppression its own annotations opened, which is
    /// no longer active once its wrapper is checked.
    fn check_unused_return_value(
        &mut self,
        expression: ExprId,
        ty: Ty,
        outer_result: Option<Span>,
    ) -> bool {
        if self.discover_anonymous_captures || self.return_value_suppressed.contains(&expression) {
            return false;
        }
        match self.file.expr(expression).clone() {
            Expr::NotNull { operand } | Expr::As { operand, .. } => {
                let ty = self.expr_types[operand.0 as usize];
                self.check_unused_return_value(operand, ty, outer_result)
            }
            Expr::Binary {
                op: BinOp::And | BinOp::Or,
                rhs,
                ..
            } if ignorable_type(self.expr_types[rhs.0 as usize]) => false,
            Expr::Elvis { lhs, rhs } => {
                let mut warned = false;
                for operand in [lhs, rhs] {
                    let ty = self.expr_types[operand.0 as usize];
                    warned |= self.check_unused_return_value(operand, ty, outer_result);
                    if warned && outer_result.is_some() {
                        break;
                    }
                }
                warned
            }
            _ => {
                // A safe call's value is its selector's made nullable; whether nobody can use it
                // is the selector's question: `x?.f()` of a `Unit` function is not reported, and
                // of a `Unit?` one is.
                let ty = match self.file.expr(expression) {
                    Expr::SafeCall { .. } => match self.safe_call_selector_types.get(&expression) {
                        Some(selector) => *selector,
                        None => return false,
                    },
                    _ => ty,
                };
                if ignorable_type(ty) {
                    return false;
                }
                if let Some(warned) = self.check_forwarded_value(expression, outer_result) {
                    return warned;
                }
                if let Some(warned) = self.report_discarded_callable(expression, outer_result) {
                    return warned;
                }
                if let Some(span) = outer_result {
                    if !matches!(
                        self.file.expr(expression),
                        Expr::Name(_)
                            | Expr::Member { .. }
                            | Expr::Call { .. }
                            | Expr::SafeCall { .. }
                            | Expr::CallableRef { .. }
                    ) {
                        self.report_unused_at(span, None);
                        return true;
                    }
                }
                false
            }
        }
    }

    fn report_discarded_callable(
        &mut self,
        expression: ExprId,
        outer_result: Option<Span>,
    ) -> Option<bool> {
        let discarded = self.discarded_callee(expression)?;
        let warned = discarded.status == ReturnValueStatus::MustUse;
        if warned {
            self.report_unused_at(
                outer_result.unwrap_or(discarded.span),
                Some(&discarded.name),
            );
        }
        Some(warned)
    }

    fn report_unused_at(&mut self, span: Span, name: Option<&str>) {
        let message = name.map_or_else(
            || "Unused return value.".to_owned(),
            |name| format!("Unused return value of '{name}'."),
        );
        self.diags
            .warning_named(span, crate::diag::names::RETURN_VALUE_NOT_USED, message);
    }

    /// Forward discard through the selected contract. A forwarded argument is checked at its own
    /// site. A lambda result reports the returned value's name at the outermost call.
    fn check_forwarded_value(&mut self, call: ExprId, outer_result: Option<Span>) -> Option<bool> {
        let contract = self.contract_for_call(call)?;
        let mut parameters = Vec::new();
        let mut lambdas = Vec::new();
        let mut forwards_parameter = false;
        let mut forwards_known_function = false;
        let mut forwards_unknown_function = false;
        for effect in &contract.effects {
            match *effect {
                Effect::ReturnsParameter { param } => {
                    forwards_parameter = true;
                    let argument = match (param, self.file.expr(call)) {
                        (ParamRef::Receiver, Expr::SafeCall { receiver, .. }) => Some(*receiver),
                        _ => self.contract_arg_expr(call, param),
                    };
                    if let Some(argument) = argument {
                        parameters.push(argument);
                    }
                }
                Effect::ReturnsResultOf { lambda } if !forwards_unknown_function => {
                    if let Some(argument) = self.contract_arg_expr(call, lambda) {
                        match self.file.expr(argument) {
                            Expr::Lambda { body, .. } => {
                                forwards_known_function = true;
                                lambdas.push((argument, *body));
                            }
                            Expr::CallableRef { .. }
                                if self.returning_reference_can_be_ignored(argument) =>
                            {
                                forwards_known_function = true;
                            }
                            _ => forwards_unknown_function = true,
                        }
                    }
                }
                _ => {}
            }
        }
        if !forwards_parameter && !forwards_known_function {
            return None;
        }
        // Earlier known lambda arguments still contribute their exits when a later argument
        // is unknown and the call itself remains responsible for its result.
        let mut warned = !forwards_parameter
            && forwards_unknown_function
            && self
                .report_discarded_callable(call, outer_result)
                .unwrap_or(false);
        if warned && outer_result.is_some() {
            return Some(true);
        }
        let mut values = Vec::new();
        for argument in parameters {
            super::conditional_branch::terminal_value_expressions(
                self.file,
                argument,
                &|expression| self.exhaustive_whens.contains(&expression),
                &mut values,
            );
        }
        values.sort_by_key(|&value| self.span(value).lo);
        values.dedup();
        for value in values.drain(..) {
            warned |= self.check_unused_return_value(
                value,
                self.expr_types[value.0 as usize],
                outer_result,
            );
            if warned && outer_result.is_some() {
                return Some(true);
            }
        }
        let span = outer_result.unwrap_or_else(|| match self.file.expr(call) {
            Expr::Call { callee, .. } => self.callee_name_span(*callee),
            Expr::SafeCall { name, .. } => self.member_name_span(call, name),
            _ => self.span(call),
        });
        for (lambda, body) in lambdas {
            self.lambda_return_values(lambda, body, &mut values);
        }
        values.sort_by_key(|&value| self.span(value).lo);
        let warned_from_lambda = values.into_iter().any(|value| {
            self.check_unused_return_value(value, self.expr_types[value.0 as usize], Some(span))
        });
        Some(warned || warned_from_lambda)
    }

    /// The expressions that produce a lambda's value: its trailing value and each value it returns.
    pub(super) fn lambda_return_values(&self, lambda: ExprId, body: ExprId, out: &mut Vec<ExprId>) {
        use super::conditional_branch::terminal_value_expressions;

        let is_exhaustive = |expression| self.exhaustive_whens.contains(&expression);
        terminal_value_expressions(self.file, body, &is_exhaustive, out);
        for (&expression, &target) in &self.expr_return_targets {
            if target == ReturnTarget::Lambda(lambda) {
                if let Expr::Return {
                    value: Some(value), ..
                } = self.file.expr(expression)
                {
                    terminal_value_expressions(self.file, *value, &is_exhaustive, out);
                }
            }
        }
        for (&statement, &target) in &self.stmt_return_targets {
            if target == ReturnTarget::Lambda(lambda) {
                if let Stmt::Return(Some(value), _) = self.file.stmt(statement) {
                    terminal_value_expressions(self.file, *value, &is_exhaustive, out);
                }
            }
        }
    }

    /// Whether `expression` is a value of the lambda being checked whose result type is still
    /// being inferred: its body (including a block-trailing conditional), a terminal value of its
    /// body, or the operand of a return to it.
    pub(super) fn is_inferred_lambda_result(&self, expression: ExprId) -> bool {
        let Some((lambda, body, constraint)) = self.lambda_returns.active_result() else {
            return false;
        };
        if matches!(constraint, LambdaResultConstraint::Fixed(_)) {
            return false;
        }
        let mut value = expression;
        for frame in self
            .conditional_flow
            .expectation_frames
            .iter()
            .rev()
            .skip(1)
        {
            let parent = frame.expression();
            if !matches!(self.file.expr(parent), Expr::Block { trailing, .. } if *trailing == Some(value))
            {
                break;
            }
            value = parent;
        }
        if self.lambda_returns.is_result_value(value) {
            return true;
        }
        let mut values = Vec::new();
        self.lambda_return_values(lambda, body, &mut values);
        values.contains(&expression)
    }

    /// A known callable reference carries the status of the declaration it invokes. Unknown
    /// function values leave the original call responsible for its result.
    fn returning_reference_can_be_ignored(&self, reference: ExprId) -> bool {
        if self.expr_types[reference.0 as usize]
            .fun_ret()
            .is_some_and(ignorable_type)
        {
            return true;
        }
        let Some(lowering) = self.expr_lowers.get(&reference) else {
            return false;
        };
        let index = self.resolved_index;
        let status_of = |declaration: Option<crate::fir::DeclarationId>, library| {
            declaration
                .and_then(|declaration| {
                    let index = index?;
                    let callable = index.callable_for_declaration(declaration)?;
                    Some(index.callable_inherited_status(callable.id).return_value)
                })
                .or(library)
        };
        let status = match lowering {
            ExprLowering::TopLevelFunctionRef(reference) => status_of(
                reference.stable_declaration,
                reference.target.return_value_status,
            ),
            ExprLowering::CallableReference { target, .. }
            | ExprLowering::AdaptedCallableReference { target, .. } => match target {
                CallableReferenceTarget::Extension {
                    callable,
                    stable_declaration,
                } => status_of(*stable_declaration, callable.return_value_status),
                CallableReferenceTarget::Member { member, .. }
                | CallableReferenceTarget::Classifier(member) => member.return_value_status,
                CallableReferenceTarget::Property(property) => property.getter.return_value_status,
                CallableReferenceTarget::TopLevelProperty(property) => property.return_value_status,
                CallableReferenceTarget::ClassifierProperty { .. } => None,
            },
            _ => None,
        };
        status.is_some_and(|status| status != ReturnValueStatus::MustUse)
    }

    /// The callable `expression` calls, or the property it reads, with its status and the span of
    /// the name that spells it.
    fn discarded_callee(&self, expression: ExprId) -> Option<Discarded> {
        let index = self.resolved_index?;
        match self.file.expr(expression) {
            Expr::Call { callee, .. } => {
                let call = self.resolved_calls.get(&expression)?;
                let (name, status) = self.call_return_value_status(index, call)?;
                Some(Discarded {
                    name,
                    status,
                    span: self.callee_name_span(*callee),
                })
            }
            Expr::SafeCall {
                name,
                args: Some(_),
                ..
            } => {
                let call = self.resolved_calls.get(&expression)?;
                let (name_of_callable, status) = self.call_return_value_status(index, call)?;
                Some(Discarded {
                    name: name_of_callable,
                    status,
                    span: self.member_name_span(expression, name),
                })
            }
            Expr::Name(_) | Expr::Member { .. } | Expr::SafeCall { args: None, .. } => {
                let (name, status) = self.property_return_value_status(index, expression)?;
                let span = match self.file.expr(expression) {
                    Expr::Member { name, .. } | Expr::SafeCall { name, .. } => {
                        self.member_name_span(expression, name)
                    }
                    _ => self.span(expression),
                };
                Some(Discarded { name, status, span })
            }
            _ => None,
        }
    }

    /// The name and return value status of the callable `call` selected.
    fn call_return_value_status(
        &self,
        index: &crate::fir::ResolvedModuleIndex,
        call: &ResolvedCall,
    ) -> Option<(String, ReturnValueStatus)> {
        if let Some(declaration) = super::deprecation_usage::call_declaration(call) {
            let callable = index.callable_for_declaration(declaration)?;
            return Some((
                index.declaration_name(declaration)?.to_string(),
                index.callable_inherited_status(callable.id).return_value,
            ));
        }
        let (name, status) = match call {
            ResolvedCall::Member(selected) => (
                selected.member.name.as_str(),
                selected.member.return_value_status,
            ),
            ResolvedCall::Companion(member) => (member.name.as_str(), member.return_value_status),
            ResolvedCall::TopLevel(call) => (
                call.callable.name.as_str(),
                call.callable.return_value_status,
            ),
            ResolvedCall::Extension(call) => (
                call.callable.name.as_str(),
                call.callable.return_value_status,
            ),
            ResolvedCall::MemberExtension { .. } | ResolvedCall::LocalFunction(_) => return None,
        };
        Some((name.to_string(), status?))
    }

    /// The name and return value status of the property `expression` reads.
    fn property_return_value_status(
        &self,
        index: &crate::fir::ResolvedModuleIndex,
        expression: ExprId,
    ) -> Option<(String, ReturnValueStatus)> {
        if let Some(entry) = self.resolved_enum_entries.get(&expression) {
            return Some((entry.name.clone(), ReturnValueStatus::MustUse));
        }
        let lowering = self.expr_lowers.get(&expression)?;
        let (declaration, getter, name) = match lowering {
            ExprLowering::MemberPropertyRead {
                stable_declaration,
                accessor,
                name,
                ..
            } => (
                *stable_declaration,
                accessor
                    .as_deref()
                    .and_then(|accessor| accessor.return_value_status),
                name,
            ),
            ExprLowering::TopLevelPropertyGet(access)
            | ExprLowering::ExtensionPropertyGet { access } => (
                access.property.stable_declaration,
                access.property.return_value_status,
                &access.property.name,
            ),
            _ => return None,
        };
        match declaration {
            Some(declaration) => {
                let property = index.property_for_declaration(declaration)?;
                Some((
                    index.declaration_name(declaration)?.to_string(),
                    index.property_return_value_status(property),
                ))
            }
            None => Some((name.clone(), getter?)),
        }
    }
}

/// Whether a value of `ty` is of a type nobody uses: `Unit`, `Nothing` or an erroneous type, or a
/// non-null `java.lang.Void`. A nullable `Unit?` or `Void?` carries information and is not.
fn ignorable_type(ty: Ty) -> bool {
    ty == Ty::Error
        || ty == Ty::Nothing
        || ty == Ty::Unit
        || (!ty.is_nullable() && ty.obj_internal() == Some(crate::types::wk::java_void()))
}
