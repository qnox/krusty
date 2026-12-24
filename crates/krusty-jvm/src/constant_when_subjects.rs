//! JVM realization of constant `when` subject temporaries.

use krusty::ir::{value_namespace_expressions, ExprId, IrExpr, IrFile};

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

        for expression in value_namespace_expressions(ir, when) {
            if matches!(ir.expr(expression), IrExpr::GetValue(slot) if *slot == index) {
                ir.exprs[expression as usize] = IrExpr::Const(literal.clone());
            }
        }

        // Reuse the outer expression's identity and type. The block has no work left, so
        // retaining it would change how the emitter places its line marks and joined value.
        let result = block as ExprId;
        ir.exprs[block] = ir.expr(when).clone();
        ir.whens.temporary_subjects.insert(result);
        if let Some(&ty) = ir.whens.exhaustive.get(&when) {
            ir.whens.exhaustive.insert(result, ty);
        }
        if let Some(&line) = ir.whens.source_lines.get(&when) {
            ir.whens.source_lines.insert(result, line);
        }
    }
}
