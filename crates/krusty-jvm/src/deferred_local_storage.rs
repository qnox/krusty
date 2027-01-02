//! JVM realization of a source local declared without an initializer.
//!
//! Inline substitution changes the local's semantic type, but kotlinc keeps the declaration's
//! original erased slot. Common IR records both facts; this pass commits the variable node to the
//! JVM slot type before representation-sensitive backend passes inspect local declarations.

use krusty::ir::{IrExpr, IrFile};
use krusty::types::stored_value_ty;

pub(super) fn realize(ir: &mut IrFile) {
    let declarations = ir
        .deferred_local_types
        .iter()
        .map(|(&expression, &declared)| (expression, declared))
        .collect::<Vec<_>>();
    for (expression, declared) in declarations {
        // A value class's `?` decides whether the slot holds the box, which the JVM spelling of a
        // reference type drops. The value class pass erases the declared type itself.
        let value_class = declared
            .non_null()
            .obj_internal()
            .is_some_and(|name| ir.is_value_class_name(name));
        let IrExpr::Variable { ty, .. } = &mut ir.exprs[expression as usize] else {
            unreachable!("deferred-local provenance must name its variable declaration")
        };
        *ty = if value_class {
            declared
        } else {
            krusty::jvm::physical_type::ir_ty_to_jvm(&stored_value_ty(declared))
        };
    }
}
