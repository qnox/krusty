//! The `Intrinsics` call a `!!` or a platform-value assertion writes over the value on the stack.

use super::frame_map::TempSlot;
use super::Emitter;
use super::{load, store};
use krusty::ir::{ExprId, IrDebugLocalProvenance, IrExpr, IrFile, IrTypeOp, NullCheck};
use krusty::jvm::classfile::CodeBuilder;
use krusty::types::Ty;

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
        self.emit_null_assertion_check_with(expression, operand, check, None, code);
    }

    /// The temporary kotlinc keeps for a platform value's check, when its line separates the
    /// store from the first load. The check is declared at the line of the last cast the checked
    /// call's operands evaluated (a written `as` or a smart cast), which differs from the line the
    /// call itself marked when the operands span lines; that line row between the store and the
    /// load keeps the pair from folding into a `dup`. The value is stored here, ahead of the check.
    pub(super) fn kept_check_temporary(
        &mut self,
        operand: ExprId,
        reserved: &TempSlot,
        code: &mut CodeBuilder,
    ) -> Option<KeptCheck> {
        let line = last_cast_line(self.ir, operand)?;
        if code
            .current_line()
            .is_none_or(|current| current == line as u16)
        {
            return None;
        }
        let ty = self.value_ty(operand);
        if !ty.is_reference() {
            return None;
        }
        let slot = reserved.slot();
        store(ty, slot, code);
        Some(KeptCheck { slot, ty, line })
    }

    pub(super) fn emit_null_assertion_check_with(
        &mut self,
        expression: ExprId,
        operand: ExprId,
        check: &NullCheck,
        kept: Option<KeptCheck>,
        code: &mut CodeBuilder,
    ) {
        // kotlinc lowers the implicit check to a temporary of the checked value
        // (`TypeOperatorLowering`), whose declaration marks the check's line once the
        // value is on the stack: after an inlined operand the mapper wrote nothing yet.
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
        if let Some(kept) = kept {
            code.mark_line(kept.line);
            load(kept.ty, kept.slot, code);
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
        if let Some(kept) = kept {
            load(kept.ty, kept.slot, code);
        }
    }
}

/// A platform value's check that reads its temporary again after the check.
#[derive(Clone, Copy)]
pub(super) struct KeptCheck {
    slot: u16,
    ty: Ty,
    line: u32,
}

/// The line of the last cast in `operand`'s evaluation, if it has one.
fn last_cast_line(ir: &IrFile, operand: ExprId) -> Option<u32> {
    fn visit(ir: &IrFile, e: ExprId, found: &mut Option<u32>) {
        match ir.expr(e) {
            IrExpr::Lambda { captures, .. } => {
                // Do not descend into an inlined lambda's body; only its captures belong to the outer call.
                for &capture in captures {
                    visit(ir, capture, found);
                }
                return;
            }
            IrExpr::Block { stmts, .. } => {
                if let Some(marker) = stmts.iter().position(|&stmt| {
                    matches!(
                        ir.debug_local_provenance(stmt),
                        Some(IrDebugLocalProvenance::LambdaFrameMarker { .. })
                    )
                }) {
                    // Only the parameter-binding statements before the frame marker belong to the
                    // outer call; the marker through `value` is the spliced lambda body.
                    for &stmt in &stmts[..marker] {
                        visit(ir, stmt, found);
                    }
                    return;
                }
            }
            _ => {}
        }
        // A written `as` or a smart cast: the casts kotlinc's call lowering gives a line of its own.
        let cast = match ir.expr(e) {
            IrExpr::TypeOp {
                op: IrTypeOp::Cast | IrTypeOp::CastNonNull,
                flow_proven,
                arg,
                ..
            } => {
                // The cast over a `!!` result is the checker's own view of the asserted value.
                (*flow_proven && !matches!(ir.expr(*arg), IrExpr::NotNullAssert { .. }))
                    || ir.written_casts.contains(&e)
            }
            _ => false,
        };
        if cast {
            if let Some(line) = ir.source_line(e).filter(|&line| line != 0) {
                *found = Some(line);
            }
        }
        krusty::ir::for_each_child(&ir.exprs, e, &mut |child| visit(ir, child, found));
    }
    let mut found = None;
    visit(ir, operand, &mut found);
    found
}
