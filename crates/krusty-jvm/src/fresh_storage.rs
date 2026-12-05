//! Which initializer values a freshly allocated JVM field already holds.
//!
//! The JVM zero-fills every field before a constructor or `<clinit>` runs. The value rule is shared
//! ([`krusty::ir::IrFile::holds_fresh_value`]); the JVM decides which physical slots are scalar.
//! Callers pass the slot type after value-class carrier realization, never a semantic declared
//! type: a boxed `Int?` is a reference whose fresh value is `null`, not `0`.

use krusty::ir::{ExprId, IrFile};
use krusty::types::Ty;

/// Does a fresh field whose physical slot is `slot` already hold the value of `expression`?
pub(crate) fn holds_fresh_value(ir: &IrFile, slot: Ty, expression: ExprId) -> bool {
    ir.holds_fresh_value(slot.is_jvm_scalar(), expression)
}

#[cfg(test)]
mod tests {
    use super::*;
    use krusty::ir::{IrConst, IrExpr};

    /// A scalar slot's fresh value is `false` or a zero of its width; a reference slot's is only
    /// `null`, so a boxed zero or `false` is a real store.
    #[test]
    fn the_fresh_value_follows_the_physical_slot() {
        let mut ir = IrFile::default();
        let zero = ir.add_expr(IrExpr::Const(IrConst::Int(0)));
        let null = ir.add_expr(IrExpr::Const(IrConst::Null));
        for (slot, zero_held, null_held) in [
            (Ty::Int, true, false),
            (Ty::UInt, true, false),
            (Ty::nullable(Ty::Int), false, true),
            (Ty::obj("fixture/Value"), false, true),
        ] {
            assert_eq!(holds_fresh_value(&ir, slot, zero), zero_held, "{slot:?}");
            assert_eq!(holds_fresh_value(&ir, slot, null), null_held, "{slot:?}");
        }
    }
}
