//! Selection of source augmented assignments as ordinary convention calls.

use super::*;

impl Checker<'_> {
    pub(super) fn try_in_place_assignment(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
        value: ExprId,
    ) -> bool {
        let Expr::Binary { op, lhs, rhs, .. } = self.file.expr(value).clone() else {
            return false;
        };
        self.try_in_place_assignment_operands(scope, statement, op, lhs, rhs, None)
    }

    pub(super) fn try_in_place_assignment_operands(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
        operation: BinOp,
        receiver: ExprId,
        argument: ExprId,
        prepared_receiver: Option<Ty>,
    ) -> bool {
        // Without an in-place operator the statement checks the same operands again as an ordinary
        // value. What they prove here (`s = f(x) + (x as String)`) must not reach the reads that
        // run before the proof, so the attempt has a frame of its own.
        let entry = scope.flow_snapshot();
        let attempt = scope.child(ScopeKind::Block);
        let in_place = self.in_place_assignment(
            &attempt,
            statement,
            operation,
            receiver,
            argument,
            prepared_receiver,
        );
        if in_place {
            CompletedFlow::capture(self, &attempt).publish(self, scope);
        } else {
            scope.restore_flow(&entry);
        }
        in_place
    }

    fn in_place_assignment(
        &mut self,
        scope: &CheckerScope<'_>,
        statement: StmtId,
        operation: BinOp,
        receiver: ExprId,
        argument: ExprId,
        prepared_receiver: Option<Ty>,
    ) -> bool {
        let Some(name) = assign_op_name(operation) else {
            return false;
        };
        let receiver_ty = match prepared_receiver {
            Some(ty) => self.set(receiver, ty),
            None => self.expr(scope, receiver),
        };
        if receiver_ty == Ty::Error {
            return false;
        }
        // Select the convention's semantic parameter shape before checking a postponed RHS.
        // `C<(Int) -> Int> += { it }` binds an extension's `<T>` from the receiver, so typing the
        // lambda without that shape first would irreversibly publish `(Any) -> Any` and make the
        // otherwise-applicable `plusAssign(T)` look inapplicable.
        let selected_parameter = self
            .selected_operator_params(scope, receiver_ty, name, &[argument])
            .and_then(|parameters| parameters.first().copied());
        let argument_ty = match selected_parameter {
            Some(expected)
                if matches!(
                    self.file.expr(argument),
                    Expr::Lambda { .. } | Expr::CallableRef { .. }
                ) || self.call_result_can_bind_expected(argument, expected) =>
            {
                self.expr_expected(scope, argument, expected)
            }
            _ => self.expr(scope, argument),
        };
        let span = self.file.stmt_spans[statement.0 as usize];
        crate::trace_compiler!(
            "resolve",
            "in-place operator name={name} receiver={receiver_ty:?} argument={argument_ty:?}"
        );
        // The operator's argument is a call argument: the selected parameter's fixed type types it.
        let outer_argument = self.checked_call_argument.committing.replace(argument);
        let resolved = self.resolve_operator_call(super::operator_calls::OperatorCall {
            scope,
            site: receiver,
            receiver: receiver_ty,
            operand: Some(receiver),
            name,
            arg_tys: &[argument_ty],
            arg_exprs: &[argument],
            span,
            expected_result: None,
        });
        self.checked_call_argument.committing = outer_argument;
        let Some((result, target)) = resolved else {
            crate::trace_compiler!(
                "resolve",
                "in-place operator name={name} receiver={receiver_ty:?} no target"
            );
            return false;
        };
        crate::trace_compiler!(
            "resolve",
            "in-place operator name={name} receiver={receiver_ty:?} selected={:?} ret={result:?}",
            target.call
        );
        if result == Ty::Error {
            return true;
        }
        if result != Ty::Unit {
            return false;
        }
        if !matches!(
            target.call.as_ref(),
            ResolvedCall::Member(_)
                | ResolvedCall::Extension(_)
                | ResolvedCall::MemberExtension { .. }
                | ResolvedCall::LocalFunction(_)
        ) {
            return false;
        }
        self.narrow_operator_receiver(receiver, &target.call);
        self.stmt_lowers
            .insert(statement, StmtLowering::PlusAssign(target));
        true
    }
}

/// The augmented-assignment operator name for a binary op (`+=` → `plusAssign`, etc.). Only the five
/// arithmetic compound operators have an `…Assign` form.
fn assign_op_name(op: BinOp) -> Option<&'static str> {
    Some(match op {
        BinOp::Add => "plusAssign",
        BinOp::Sub => "minusAssign",
        BinOp::Mul => "timesAssign",
        BinOp::Div => "divAssign",
        BinOp::Rem => "remAssign",
        _ => return None,
    })
}
