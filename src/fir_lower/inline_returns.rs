//! Checked return realization at local-callable boundaries.
//!
//! The inline templates built from these callables are prepared by `inline_expansion`; here a
//! materialized callable's own bare returns carry the `Unit` value its method returns.

use crate::inline_expansion::reachable_checked_returns;
use crate::ir::{ExprId, IrExpr, IrFile};

/// Lambda implementation methods return language `Unit` through a value carrier. Make every
/// checked local bare return produce that value just as the implicit epilogue does. Ordinary
/// Unit-returning source functions call this with `unit_as_value == false` and retain a void return.
pub(super) fn materialize_unit_callable_returns(ir: &mut IrFile, roots: &[ExprId]) {
    for root in roots {
        for (returned, depth) in reachable_checked_returns(ir, *root) {
            if depth != 0 || !matches!(ir.expr(returned), IrExpr::Return(None)) {
                continue;
            }
            let unit = ir.add_expr(IrExpr::UnitInstance);
            ir.exprs[returned as usize] = IrExpr::Return(Some(unit));
        }
    }
}
