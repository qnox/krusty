//! Copies of a delegate field's declaration store.
//!
//! A compiler plugin that generates a second constructor copies the class's initializers into it,
//! the delegate field's store among them. A JVM realization that removes or repurposes the field
//! rewrites the declaration store; kotlinc's delegation lowerings leave nothing where a copy stood.
//! A field a property-reference delegate retires is gone before plugins generate their members.

use krusty::ir::{ClassId, ExprId, IrExpr, IrFile};

/// Every store of `class`'s field `field` other than its declaration store.
pub(crate) fn copied_stores(
    ir: &IrFile,
    class: ClassId,
    field: u32,
    declaration: ExprId,
) -> Vec<ExprId> {
    (0..ir.exprs.len() as ExprId)
        .filter(|&expression| expression != declaration)
        .filter(|&expression| {
            matches!(ir.expr(expression), IrExpr::SetField { class: owner, index, .. }
                if *owner == class && *index == field)
        })
        .collect()
}

/// Remove `stores` from the statements that run them. Their nodes stay in the arena, which later
/// passes walk whole, so neither a store nor its value may still name the retired storage or
/// delegate. The receiver is left alone: a generated body shares one `this` node.
pub(crate) fn drop_stores(ir: &mut IrFile, stores: &[ExprId]) {
    for &store in stores {
        let IrExpr::SetField { value, .. } = *ir.expr(store) else {
            unreachable!("a copied declaration store writes its field");
        };
        let mut pending = vec![value];
        while let Some(expression) = pending.pop() {
            krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
            ir.exprs[expression as usize] = IrExpr::Const(krusty::ir::IrConst::Null);
        }
        ir.exprs[store as usize] = IrExpr::Block {
            stmts: Vec::new(),
            value: None,
        };
    }
    for expression in &mut ir.exprs {
        if let IrExpr::Block { stmts, .. } = expression {
            stmts.retain(|statement| !stores.contains(statement));
        }
    }
}
