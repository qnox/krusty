//! Checked bottom-value completion at the common-IR/backend boundary.
//!
//! Kotlin's non-null `Nothing` is semantically divergent, but some target calls and assertions
//! still have a physical fallthrough path. Common lowering records that mismatch once as
//! [`IrExpr::BottomValue`]. A backend emits the producer according to its own representation and
//! then realizes the recorded completion mode without re-reading AST shape or logical-type maps.

use super::{
    for_each_child, Callee, ExprId, IrCheckedOperation, IrConst, IrExpr, IrFile, IrTypeOp,
};
use crate::types::Ty;

/// What a discarded use of a checked bottom value does. Value uses always terminate; a substituted
/// generic result is the Kotlin/JVM exception, where kotlinc discards the erased result and permits
/// statement fallthrough.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IrBottomValueCompletion {
    Diverge,
    FallThroughWhenDiscarded,
}

impl IrBottomValueCompletion {
    pub fn diverges_when_discarded(self) -> bool {
        self == Self::Diverge
    }
}

/// Attach the semantic completion contract to a freshly lowered expression. The checked type is
/// passed directly by the frontend; this module never reconstructs it from spelling or target ABI.
pub(crate) fn complete_bottom_value(
    ir: &mut IrFile,
    expression: ExprId,
    checked_type: Ty,
) -> ExprId {
    if checked_type.is_nullable() || checked_type.non_null() != Ty::Nothing {
        return expression;
    }
    let Some(completion) = completion_for(ir, expression) else {
        return expression;
    };
    ir.add_expr(IrExpr::BottomValue {
        producer: expression,
        completion,
    })
}

fn completion_for(ir: &IrFile, mut expression: ExprId) -> Option<IrBottomValueCompletion> {
    let mut substituted_generic = false;
    loop {
        match ir.expr(expression) {
            IrExpr::BottomValue { .. } => return None,
            IrExpr::TypeOp {
                op: IrTypeOp::ImplicitCoercion,
                arg,
                type_operand,
                ..
            } if !type_operand.is_nullable() && type_operand.non_null() == Ty::Nothing => {
                substituted_generic = true;
                expression = *arg;
            }
            IrExpr::Block {
                value: Some(value), ..
            } => expression = *value,
            IrExpr::NotNullAssert { .. } => return Some(IrBottomValueCompletion::Diverge),
            IrExpr::MethodCall { .. } => return Some(invoked_completion(substituted_generic)),
            IrExpr::Call { callee, .. } if physically_invoked(callee) => {
                return Some(invoked_completion(substituted_generic));
            }
            IrExpr::InvokeFunction { .. } => {
                return Some(invoked_completion(substituted_generic));
            }
            // A property read is still the checked operation here. Realization replaces that node
            // in place with the accessor call or field load, so the completion has to be chosen
            // before the producer has a call shape. The accessor's descriptor returns
            // `java/lang/Void`, one physical word the statement discard would otherwise leave on
            // the stack.
            IrExpr::PropertyRead { .. } => return Some(invoked_completion(substituted_generic)),
            IrExpr::Checked(operation) if property_read(operation) => {
                return Some(invoked_completion(substituted_generic));
            }
            _ => return None,
        }
    }
}

fn invoked_completion(substituted_generic: bool) -> IrBottomValueCompletion {
    if substituted_generic {
        IrBottomValueCompletion::FallThroughWhenDiscarded
    } else {
        IrBottomValueCompletion::Diverge
    }
}

fn property_read(operation: &IrCheckedOperation) -> bool {
    matches!(
        operation,
        IrCheckedOperation::PropertyRead { .. }
            | IrCheckedOperation::ExternalPropertyRead { .. }
            | IrCheckedOperation::LateinitFieldRead { .. }
            | IrCheckedOperation::BackingFieldRead { .. }
    )
}

fn physically_invoked(callee: &Callee) -> bool {
    match callee {
        Callee::Intrinsic { .. } => false,
        Callee::Static { inline, .. } => !inline.can_inline(),
        _ => true,
    }
}

impl IrFile {
    pub fn expr_diverges_by(
        &self,
        expression: ExprId,
        leaf: &impl Fn(ExprId, &IrExpr) -> bool,
    ) -> bool {
        self.expr_diverges_with_completion(expression, false, &|_| true, leaf)
    }

    /// Whether `expression` holds a `break` that can leave the loop whose body it is: an unlabeled
    /// one outside every nested loop, or any labeled one (which may name this loop). A lambda is a
    /// boundary.
    fn loop_is_left_by_break(&self, expression: ExprId, nested: bool) -> bool {
        match self.expr(expression) {
            IrExpr::Break {
                label,
                inline_return,
            } => label.is_some() || *inline_return || !nested,
            IrExpr::Lambda { .. } => false,
            other => {
                let nested = nested || matches!(other, IrExpr::While { .. });
                let mut found = false;
                for_each_child(&self.exprs, expression, &mut |child| {
                    found = found || self.loop_is_left_by_break(child, nested);
                });
                found
            }
        }
    }

    /// Whether evaluating `expression` for effect always transfers control. A bottom completion
    /// selected as [`IrBottomValueCompletion::FallThroughWhenDiscarded`] is non-divergent only at
    /// the discarded root/branch position; operands consumed by another operation remain value
    /// uses and therefore still diverge.
    pub fn expr_discarding_diverges_by(
        &self,
        expression: ExprId,
        leaf: &impl Fn(ExprId, &IrExpr) -> bool,
    ) -> bool {
        self.expr_diverges_with_completion(expression, true, &|_| true, leaf)
    }

    /// Compute divergence for a consumer that may leave bottom producers without their
    /// synthesized completion. Explicit control transfers still diverge in either mode.
    pub fn expr_diverges_with_completion(
        &self,
        expression: ExprId,
        discarded: bool,
        complete_bottom: &impl Fn(ExprId) -> bool,
        leaf: &impl Fn(ExprId, &IrExpr) -> bool,
    ) -> bool {
        match self.expr(expression) {
            IrExpr::Return(_)
            | IrExpr::Throw { .. }
            | IrExpr::Break { .. }
            | IrExpr::Continue { .. } => true,
            IrExpr::BottomValue {
                producer,
                completion,
            } => {
                if complete_bottom(expression) {
                    !discarded || completion.diverges_when_discarded()
                } else {
                    self.expr_diverges_with_completion(*producer, discarded, complete_bottom, leaf)
                }
            }
            IrExpr::Block { stmts, value } => {
                stmts.last().is_some_and(|stmt| {
                    self.expr_diverges_with_completion(*stmt, true, complete_bottom, leaf)
                }) || value.is_some_and(|value| {
                    self.expr_diverges_with_completion(value, discarded, complete_bottom, leaf)
                })
            }
            IrExpr::TypeOp { arg, .. } => {
                self.expr_diverges_with_completion(*arg, false, complete_bottom, leaf)
            }
            IrExpr::SetValue { value, .. } | IrExpr::SetStatic { value, .. } => {
                self.expr_diverges_with_completion(*value, false, complete_bottom, leaf)
            }
            IrExpr::SetField {
                receiver, value, ..
            } => {
                self.expr_diverges_with_completion(*receiver, false, complete_bottom, leaf)
                    || self.expr_diverges_with_completion(*value, false, complete_bottom, leaf)
            }
            IrExpr::While {
                cond, body, update, ..
            } => {
                matches!(self.expr(*cond), IrExpr::Const(IrConst::Boolean(true)))
                    && !self.loop_is_left_by_break(*body, false)
                    && update.is_none_or(|update| !self.loop_is_left_by_break(update, false))
            }
            IrExpr::When { branches, .. } => {
                branches.iter().any(|(condition, _)| condition.is_none())
                    && branches.iter().all(|(_, body)| {
                        self.expr_diverges_with_completion(*body, discarded, complete_bottom, leaf)
                    })
            }
            IrExpr::Try {
                body,
                catches,
                finally,
                ..
            } => {
                finally.is_some_and(|finally| {
                    self.expr_diverges_with_completion(finally, true, complete_bottom, leaf)
                }) || (self.expr_diverges_with_completion(*body, discarded, complete_bottom, leaf)
                    && catches.iter().all(|catch| {
                        self.expr_diverges_with_completion(
                            catch.body,
                            discarded,
                            complete_bottom,
                            leaf,
                        )
                    }))
            }
            _ => leaf(expression, self.expr(expression)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bottom_completion_obeys_the_expression_use_context() {
        let mut ir = IrFile::with_package(None);
        let producer = ir.add_expr(IrExpr::UnitInstance);
        let fallthrough = ir.add_expr(IrExpr::BottomValue {
            producer,
            completion: IrBottomValueCompletion::FallThroughWhenDiscarded,
        });
        let diverging = ir.add_expr(IrExpr::BottomValue {
            producer,
            completion: IrBottomValueCompletion::Diverge,
        });
        let consumed = ir.add_expr(IrExpr::SetValue {
            var: 0,
            value: fallthrough,
        });

        let no_leaf_diverges = |_: ExprId, _: &IrExpr| false;
        assert!(!ir.expr_discarding_diverges_by(fallthrough, &no_leaf_diverges));
        assert!(ir.expr_diverges_by(fallthrough, &no_leaf_diverges));
        assert!(ir.expr_discarding_diverges_by(diverging, &no_leaf_diverges));
        assert!(ir.expr_discarding_diverges_by(consumed, &no_leaf_diverges));
    }

    #[test]
    fn a_checked_nothing_property_read_diverges_until_realization() {
        let mut ir = IrFile::with_package(None);
        let read = ir.add_expr(IrExpr::Checked(Box::new(
            IrCheckedOperation::PropertyRead {
                target: crate::fir::PropertyId::from_raw(0),
                dispatch_receiver: None,
                extension_receiver: None,
                context_arguments: Vec::new(),
                substitutions: Vec::new(),
            },
        )));
        let completed = complete_bottom_value(&mut ir, read, Ty::Nothing);
        let IrExpr::BottomValue {
            producer,
            completion: IrBottomValueCompletion::Diverge,
        } = ir.expr(completed)
        else {
            panic!("a Nothing property read must select divergent completion")
        };
        assert_eq!(*producer, read);

        let coerced = ir.add_expr(IrExpr::type_op(
            IrTypeOp::ImplicitCoercion,
            read,
            Ty::Nothing,
        ));
        let substituted = complete_bottom_value(&mut ir, coerced, Ty::Nothing);
        assert!(matches!(
            ir.expr(substituted),
            IrExpr::BottomValue {
                completion: IrBottomValueCompletion::FallThroughWhenDiscarded,
                ..
            }
        ));
    }

    #[test]
    fn a_checked_nothing_function_value_invocation_has_bottom_completion() {
        let mut ir = IrFile::with_package(None);
        let function = ir.add_expr(IrExpr::GetValue(0));
        let invocation = ir.add_expr(IrExpr::InvokeFunction {
            func: function,
            args: Vec::new(),
            params: Vec::new(),
            ret: Ty::Nothing,
            owner: None,
        });

        let completed = complete_bottom_value(&mut ir, invocation, Ty::Nothing);

        assert!(matches!(
            ir.expr(completed),
            IrExpr::BottomValue {
                producer,
                completion: IrBottomValueCompletion::Diverge,
            } if *producer == invocation
        ));
    }
}
