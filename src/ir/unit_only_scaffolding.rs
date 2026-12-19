//! Whether an expression emits no instruction of its own.

use super::{ExprId, IrExpr, IrFile};

impl IrFile {
    /// Whether `expression` reduces to empty block scaffolding and `Unit` values that emit no
    /// instructions of their own.
    pub fn is_unit_only_scaffolding(&self, expression: ExprId) -> bool {
        match self.expr(expression) {
            IrExpr::UnitInstance => true,
            IrExpr::Block { stmts, value } => {
                stmts
                    .iter()
                    .all(|&statement| self.is_unit_only_scaffolding(statement))
                    && value.is_none_or(|value| self.is_unit_only_scaffolding(value))
            }
            _ => false,
        }
    }
}
