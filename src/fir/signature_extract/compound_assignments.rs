//! Compact flow effects of simple-name assignments and augmented assignments.

use crate::ast::{BinOp, Expr, ExprId, File};
use crate::fir::SigBinaryOperator;

use super::{
    DeferredValueSelection, ExpressionForm, OriginId, SigExpr, SigExprId,
    SignatureConstraintExtractor, SignatureScopeId,
};

impl SignatureConstraintExtractor {
    fn lexical_operator_function_value(&self, spelling: &str) -> Option<SigExprId> {
        self.lexical_callables.iter().rev().find_map(|values| {
            values
                .get(spelling)
                .filter(|callable| callable.has_receiver && callable.operator)
                .map(|callable| callable.value)
        })
    }

    pub(super) fn simple_name_assignment(
        &mut self,
        file: &File,
        name: &str,
        value: ExprId,
        scope: SignatureScopeId,
        origin: &mut impl FnMut(crate::diag::Span) -> OriginId,
    ) -> Result<SigExprId, ExpressionForm> {
        // `this` is a value rather than a variable, so `this op= x` can only be `this.opAssign(x)`,
        // whose selected receiver is evidence for a builder's type argument.
        if name == "this" && !file.value_operator_spans.contains_key(&value.0) {
            if let Expr::Binary { op, lhs, rhs, .. } = file.expr(value) {
                let spelling = match op {
                    BinOp::Add => Some("plusAssign"),
                    BinOp::Sub => Some("minusAssign"),
                    BinOp::Mul => Some("timesAssign"),
                    BinOp::Div => Some("divAssign"),
                    BinOp::Rem => Some("remAssign"),
                    _ => None,
                };
                if let Some(spelling) = spelling {
                    let (lhs, rhs, value) = (*lhs, *rhs, value);
                    let receiver = self.expression(file, lhs, scope, origin)?;
                    let argument = self.expression(file, rhs, scope, origin)?;
                    let call_origin = origin(file.expr_spans[value.0 as usize]);
                    return Ok(self.member_call(
                        receiver,
                        spelling,
                        [argument],
                        scope,
                        call_origin,
                    ));
                }
            }
        }
        let effect = self.expression(file, value, scope, origin)?;
        let is_compound = !file.value_operator_spans.contains_key(&value.0)
            && matches!(
                file.expr(value),
                Expr::Binary {
                    op: BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem,
                    lhs,
                    ..
                } if matches!(file.expr(*lhs), Expr::Name(lhs) if lhs == name)
            );
        let deferred = if is_compound {
            match self.graph.expr(effect) {
                Some(SigExpr::Binary {
                    lhs, rhs, operator, ..
                }) => Some((
                    lhs,
                    rhs,
                    operator,
                    origin(file.expr_spans[value.0 as usize]),
                )),
                _ => None,
            }
        } else {
            None
        };
        let binding = self.lexical_binding_identity(name);
        let binding_is_property = binding.is_none() && !is_compound;
        match deferred {
            Some((receiver, argument, operator, statement_origin)) => {
                let spelling = match operator {
                    SigBinaryOperator::Add => "plusAssign",
                    SigBinaryOperator::Subtract => "minusAssign",
                    SigBinaryOperator::Multiply => "timesAssign",
                    SigBinaryOperator::Divide => "divAssign",
                    SigBinaryOperator::Remainder => "remAssign",
                    _ => unreachable!("compound extraction admits only arithmetic operators"),
                };
                let local_operator = self.lexical_operator_function_value(spelling);
                self.defer_compound_boolean_val_invalidation(
                    name,
                    receiver,
                    argument,
                    operator,
                    local_operator,
                    scope,
                    statement_origin,
                );
                if let Some(binding) = binding {
                    let operands = self
                        .graph
                        .add_operands([receiver, argument].into_iter().chain(local_operator));
                    let updated = self.graph.add_expr(SigExpr::InPlaceAssignmentNarrowed {
                        value: effect,
                        narrowed: receiver,
                        operands,
                        operator,
                        scope,
                        origin: statement_origin,
                    });
                    let previous = self.lexical_values[binding.scope]
                        .get(&binding.name)
                        .copied()
                        .expect("a resolved assignment binding remains in its lexical scope");
                    let updated = self.updated_mutable_local(previous, updated);
                    self.lexical_values[binding.scope].insert(binding.name, updated);
                }
            }
            None => {
                self.forget_boolean_vals_depending_on(name);
                if let Some(binding) = binding {
                    let previous = self.lexical_values[binding.scope]
                        .get(&binding.name)
                        .copied()
                        .expect("a resolved assignment binding remains in its lexical scope");
                    let updated = self.updated_mutable_local(previous, effect);
                    self.lexical_values[binding.scope].insert(binding.name, updated);
                }
            }
        }
        // A write to a property is evidence for a builder's type argument: the value flows into the
        // declared type of the selected property. `field` names storage, not a property to select.
        if binding_is_property && name != "field" && !self.lambda_returns.is_empty() {
            let spelling = self.graph.intern_name(name);
            let target_origin = origin(file.expr_spans[value.0 as usize]);
            let selection = self.graph.add_value_selection(DeferredValueSelection {
                scope,
                spelling,
                origin: target_origin,
                expected: None,
            });
            let target = self.graph.add_expr(SigExpr::Value(selection));
            return Ok(self.graph.expected_value(effect, target, scope));
        }
        Ok(effect)
    }

    /// `receiver.name = value`, with the value flowing into the selected property's type.
    pub(super) fn member_assignment_effects(
        &mut self,
        file: &File,
        (receiver, name, safe): (ExprId, &str, bool),
        value: ExprId,
        scope: SignatureScopeId,
        origin: &mut impl FnMut(crate::diag::Span) -> OriginId,
    ) -> Result<[SigExprId; 2], ExpressionForm> {
        let receiver = self.expression(file, receiver, scope, origin)?;
        let effect = self.expression(file, value, scope, origin)?;
        if self.lambda_returns.is_empty() {
            return Ok([receiver, effect]);
        }
        let target_origin = origin(file.expr_spans[value.0 as usize]);
        let selected = match safe {
            true => self.graph.add_expr(Self::not_null_operator(file, receiver)),
            false => receiver,
        };
        let target = self.member(selected, name, scope, target_origin);
        Ok([receiver, self.graph.expected_value(effect, target, scope)])
    }
}
