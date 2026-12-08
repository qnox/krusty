//! JVM realization of constant `when` subject temporaries.

use krusty::ir::{for_each_child, IrExpr, IrFile};

/// JVM optimization substitutes a constant initializer for reads of a compiler-generated
/// subject. The common block still models one evaluation for other targets. Named subjects
/// retain their locals and source lifetime.
pub(crate) fn realize(ir: &mut IrFile) {
    for block in 0..ir.exprs.len() {
        let IrExpr::Block {
            stmts,
            value: Some(when),
        } = &ir.exprs[block]
        else {
            continue;
        };
        let when = *when;
        if !ir.whens.temporary_subjects.contains(&when) {
            continue;
        }
        let [temporary] = stmts.as_slice() else {
            continue;
        };
        let IrExpr::Variable {
            index,
            init: Some(initializer),
            named: false,
            ..
        } = *ir.expr(*temporary)
        else {
            continue;
        };
        let IrExpr::Const(literal) = ir.expr(initializer) else {
            continue;
        };
        let literal = literal.clone();

        let mut pending = vec![when];
        while let Some(expression) = pending.pop() {
            if matches!(ir.expr(expression), IrExpr::GetValue(slot) if *slot == index) {
                ir.exprs[expression as usize] = IrExpr::Const(literal.clone());
            } else {
                for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
            }
        }
        ir.exprs[block] = IrExpr::Block {
            stmts: Vec::new(),
            value: Some(when),
        };
    }
}
