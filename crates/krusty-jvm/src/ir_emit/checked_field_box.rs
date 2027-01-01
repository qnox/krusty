//! A not-null check on a Java field declared as a box of a scalar, which Kotlin types as the
//! scalar itself. kotlinc checks the box and unboxes what it checked.

use super::scalar_coercion::unbox_prim_from_descriptor;
use super::{CodeBuilder, Emitter, PropertyOperation};
use krusty::ir::{ExprId, IrExpr, NullCheck};
use krusty::jvm::inline::PropertyAccess;
use krusty::types::Ty;

impl Emitter<'_> {
    /// Emit `assertion` over `operand` when `operand` reads such a field, leaving the scalar. Every
    /// other read keeps unboxing where it happens, so only the check sees the box.
    pub(super) fn emit_checked_boxed_field(
        &mut self,
        assertion: ExprId,
        operand: ExprId,
        check: &NullCheck,
        code: &mut CodeBuilder,
    ) -> bool {
        let scalar = self.value_ty(operand);
        let IrExpr::PropertyRead {
            receiver,
            owner,
            name,
            ty,
            interface,
            operation,
            declaration,
        } = self.ir.expr(operand).clone()
        else {
            return false;
        };
        if !scalar.is_jvm_scalar() {
            return false;
        }
        // The read at the nullable type is the read that keeps the box.
        let boxed = Ty::nullable(ty);
        let operation = PropertyOperation {
            expression: operation.unwrap_or(operand),
            receiver,
            owner,
            name: &name,
            ty: &boxed,
            interface,
            declaration,
        };
        let access = self.select_property_read_access(&operation);
        let PropertyAccess::Field { descriptor, .. } = &access else {
            return false;
        };
        if !descriptor.starts_with('L') {
            return false;
        }
        // kotlinc unboxes a number through `Number`, a `Boolean` or `Char` through its own class.
        let source = if matches!(scalar, Ty::Boolean | Ty::Char) {
            descriptor.clone()
        } else {
            "Ljava/lang/Object;".into()
        };
        self.emit_realized_property_read(&operation, access, code);
        self.emit_null_assertion_check(assertion, operand, check, code);
        unbox_prim_from_descriptor(self.cw, code, &source, scalar);
        true
    }
}
