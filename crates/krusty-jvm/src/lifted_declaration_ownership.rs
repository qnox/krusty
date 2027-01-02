//! Physical ownership of local declarations after a lambda becomes a class.

use krusty::ir::{Callee, ClassId, FunId, IrExpr, IrFile};

/// Move the declarations selected by stable [`FunId`] into `class` and retarget every static call
/// to the same identities. Selection belongs to the ordinary- or suspend-lambda realization that
/// knows its lifting scope; physical owner mutation is shared so neither path can move a method
/// without moving its calls.
pub(super) fn move_lifted_declarations_to_class(
    ir: &mut IrFile,
    class: ClassId,
    declared: &[FunId],
) {
    if declared.is_empty() {
        return;
    }
    let mut declared = declared.to_vec();
    declared.sort_unstable();
    declared.dedup();
    let owner = ir.classes[class as usize].fq_name;
    for &function in &declared {
        ir.detach_class_method(function);
        ir.classes[class as usize].methods.push(function);
        ir.note_class_method(class, function);
        ir.class_static_local_functions.insert(function, owner);
        let mut pending = Vec::from_iter(ir.functions[function as usize].body);
        while let Some(expression) = pending.pop() {
            ir.expression_owners.insert(expression, owner);
            krusty::ir::for_each_child(&ir.exprs, expression, &mut |child| pending.push(child));
        }
    }
    for expression in &mut ir.exprs {
        let IrExpr::Call {
            callee: call_callee,
            ..
        } = expression
        else {
            continue;
        };
        let (Callee::ClassStatic {
            owner: called,
            function,
        }
        | Callee::ClassStaticWithDefaults {
            owner: called,
            function,
            ..
        }
        | Callee::ClassStaticDefault {
            owner: called,
            function,
        }) = &mut **call_callee
        else {
            continue;
        };
        if declared.binary_search(function).is_ok() {
            *called = owner;
        }
    }
}
