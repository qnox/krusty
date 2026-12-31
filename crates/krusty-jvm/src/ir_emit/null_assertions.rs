//! The `Intrinsics` call a `!!` or a platform-value assertion writes over the value on the stack.

use super::{load, Emitter};
use krusty::ir::{ExprId, NullCheck};
use krusty::jvm::classfile::CodeBuilder;

/// How a read of a Kotlin property was physically realized, which kotlinc's platform-value check
/// message names.
pub(super) enum PropertyReadRealization {
    /// The field or accessor the read emitted, as the message names it.
    Named(String),
    /// The synthetic accessor of the property's getter, read from another class.
    SyntheticAccessor,
}

impl Emitter<'_> {
    /// Remember how the property read `read` was physically realized, for the platform-value
    /// check that may wrap it.
    pub(super) fn record_property_read_realization(
        &mut self,
        read: ExprId,
        realization: PropertyReadRealization,
    ) {
        self.operand_lines
            .property_read_realizations
            .insert(read, realization);
    }

    /// Check the reference on top of the stack against null, leaving it in place.
    /// Read the temporary of an unnamed check, at the line kotlinc gives the check of a block's
    /// result: the last value the block dropped, ahead of the temporary's read. Returns whether the
    /// read was emitted.
    pub(super) fn emit_check_read_at_dropped_value_line(
        &mut self,
        operand: ExprId,
        code: &mut CodeBuilder,
    ) -> bool {
        let krusty::ir::IrExpr::GetValue(local) = self.ir.expr(operand) else {
            return false;
        };
        let Some(line) = self.operand_lines.discarded_values.take_for_check(*local) else {
            return false;
        };
        let Some(&(slot, jt)) = self.slots.get(local) else {
            return false;
        };
        code.mark_line(line);
        self.operand_lines
            .discarded_values
            .checked_at_a_line(*local);
        self.load_constructor_value(*local, jt, slot, code);
        true
    }

    pub(super) fn emit_null_assertion_check(
        &mut self,
        expression: ExprId,
        operand: ExprId,
        check: &NullCheck,
        code: &mut CodeBuilder,
    ) {
        // kotlinc lowers the implicit check to a temporary of the checked value
        // (`TypeOperatorLowering`), whose declaration marks the check's line once the
        // value is on the stack: after an inlined operand the mapper wrote nothing yet.
        // The check's declaration marks the checked expression's own line first. A smart-cast read
        // inside the value moves the line of the temporary's read: that entry stands between the
        // store and the load, which keeps kotlinc's `astore; aload` pair from folding into a `dup`.
        if matches!(check, NullCheck::Named { .. })
            || (matches!(check, NullCheck::Source) && self.declared_assertion == Some(expression))
        {
            self.mark_expression_start(expression, code);
            // The check of a platform value is a statement of its block as well: its line is the
            // one kotlinc gives the check of the block's result, as for a dropped value.
            let line = self
                .ir
                .source_line(expression)
                .filter(|&line| line != 0)
                .map(|line| self.mapped_expression_line(expression, line));
            self.operand_lines.discarded_values.dropped(line);
        }
        let read_line = match check {
            NullCheck::Named { line, .. } => *line,
            _ => None,
        };
        let kept_temporary = read_line.map(|line| {
            let ty = self.value_ty(operand);
            let kept = self.spill_operand(operand, ty, code);
            self.mark_expression_line(expression, line, code);
            kept
        });
        if let Some((slot, ty, _)) = kept_temporary {
            load(ty, slot, code);
        } else {
            code.dup();
        }
        // A platform value narrowed to a declared non-null type names the checked expression
        // in its failure (`getenv(...) must not be null`); `x!!` has no such name and uses the
        // one-argument form. Both consume the duplicate and leave the value in place.
        let m = match check {
            NullCheck::Named {
                message,
                kotlin_property,
                ..
            } => {
                // kotlinc describes a Kotlin property by how the read was realized: the field of
                // a direct read, the synthetic accessor of a read from another class. The checker
                // names the property, and the emitter formats the realization it chose.
                let read = match self.ir.expr(operand) {
                    krusty::ir::IrExpr::PropertyRead {
                        operation: Some(operation),
                        ..
                    } => *operation,
                    _ => operand,
                };
                let realization = kotlin_property.as_ref().and_then(|property| {
                    let realization = self
                        .operand_lines
                        .property_read_realizations
                        .remove(&read)?;
                    Some(match realization {
                        PropertyReadRealization::Named(described) => described,
                        PropertyReadRealization::SyntheticAccessor => {
                            let accessor =
                                crate::private_static_access::member_property_accessor_name(
                                    &krusty::names::property_getter_name(property),
                                    false,
                                );
                            format!("{accessor}(...)")
                        }
                    })
                });
                code.push_string(realization.as_deref().unwrap_or(message), self.cw);
                self.cw.methodref(
                    "kotlin/jvm/internal/Intrinsics",
                    "checkNotNullExpressionValue",
                    "(Ljava/lang/Object;Ljava/lang/String;)V",
                )
            }
            NullCheck::Source | NullCheck::Unnamed { .. } => self.cw.methodref(
                "kotlin/jvm/internal/Intrinsics",
                "checkNotNull",
                "(Ljava/lang/Object;)V",
            ),
        };
        let arguments = if matches!(check, NullCheck::Named { .. }) {
            2
        } else {
            1
        };
        code.invokestatic(m, arguments, 0);
        if let Some((slot, ty, lease)) = kept_temporary {
            load(ty, slot, code);
            self.release_temporary(lease);
        }
    }
}
