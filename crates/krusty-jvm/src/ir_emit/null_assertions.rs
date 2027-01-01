//! The `Intrinsics` call a `!!` or a platform-value assertion writes over the value on the stack.

use super::Emitter;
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
    /// kotlinc checks a Java value of a value class (`V!`) as its box: the carrier on the stack is
    /// boxed, null-guarded, before the check reads it.
    pub(super) fn box_flexible_value_class_operand(
        &mut self,
        operand: ExprId,
        code: &mut CodeBuilder,
    ) {
        if self.erased_reference_result(operand).is_some() {
            return;
        }
        let Some(logical) = self.ir.logical_type(operand) else {
            return;
        };
        let krusty::types::TyKind::PlatformNullable(inner) = logical.kind() else {
            return;
        };
        let Some(value_class) = inner.obj_internal().filter(|&class| {
            self.ir.is_value_class_name(class)
                && !crate::value_classes::nullable_value_class_is_boxed(self.ir, class)
        }) else {
            return;
        };
        let Some(expected_carrier) =
            crate::value_classes::boxed_value_class_carrier(self.ir, value_class)
        else {
            return;
        };
        let expected_carrier = krusty::jvm::method_descriptors::jvm_declared_ty(&expected_carrier);
        let carrier = self.value_ty(operand);
        if !carrier.is_reference()
            || carrier.non_null().obj_internal() == Some(value_class)
            || !krusty::jvm::names::same_type_descriptor(expected_carrier, carrier)
        {
            return;
        }
        super::value_class_adapters::emit_value_class_box_adapter(
            self.cw,
            code,
            value_class,
            expected_carrier,
            true,
        );
    }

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
        if matches!(check, NullCheck::Named { .. })
            || (matches!(check, NullCheck::Source) && self.declared_assertion == Some(expression))
        {
            self.mark_expression_start(expression, code);
        }
        code.dup();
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
    }
}
