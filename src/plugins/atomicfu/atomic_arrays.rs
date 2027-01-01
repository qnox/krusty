//! The JVM lowering of a class's atomic arrays, as kotlinc's `AtomicfuJvmIrTransformer` lowers
//! them: each one becomes a `java.util.concurrent.atomic` array of its elements.
//!
//! For `private val slots = AtomicIntArray(size)` in class `C` that is
//!
//! ```text
//! private final synthetic AtomicIntegerArray slots;            // at the property's place
//! private final synthetic AtomicIntegerArray getSlots();       // returns the field
//! ```
//!
//! initialized with `new AtomicIntegerArray(size)`. A `Long` array becomes an `AtomicLongArray`, a
//! Boolean one an `AtomicIntegerArray` of 1 and 0, and `atomicArrayOfNulls<T>(size)` an
//! `AtomicReferenceArray`. An operation on an element calls the array's own function with the
//! element's index: `slots[i].incrementAndGet()` becomes `getSlots().incrementAndGet(i)`.

use super::field_updaters::{accessor_name, member, publish, returned, LoweredUpdater};
use super::source_facts::{ExtensionHandler, JvmAtomic, PACKAGE};
use crate::ir::{Callee, ClassId, ExprId, IrExpr, IrFile};
use crate::plugins::PluginSourceView;
use crate::types::{type_name, Ty, Visibility};

/// The constructor's store of an atomic array's field, and the size the array is created with:
/// `AtomicIntArray(size)`, `AtomicLongArray(size)`, `AtomicBooleanArray(size)` or
/// `atomicArrayOfNulls<T>(size)`.
pub(super) fn initializer(
    ir: &IrFile,
    source: &PluginSourceView<'_>,
    class: ClassId,
    field: u32,
) -> Option<(ExprId, ExprId)> {
    let body = ir.classes[class as usize].init_body?;
    let IrExpr::Block { stmts, .. } = &ir.exprs[body as usize] else {
        return None;
    };
    stmts.iter().find_map(|&statement| {
        let IrExpr::SetField {
            class: stored,
            index,
            value,
            ..
        } = &ir.exprs[statement as usize]
        else {
            return None;
        };
        if (*stored, *index) != (class, field) {
            return None;
        }
        let size = match &ir.exprs[*value as usize] {
            IrExpr::New { internal, args, .. }
                if ["AtomicIntArray", "AtomicLongArray", "AtomicBooleanArray"]
                    .into_iter()
                    .any(|name| *internal == type_name(&format!("{PACKAGE}/{name}"))) =>
            {
                args.as_slice()
            }
            IrExpr::Call { callee, args, .. } => {
                let Callee::External { target, .. } = &**callee else {
                    return None;
                };
                let declaration = source.checked.dependency_callable(*target)?;
                if declaration.owner != type_name(PACKAGE)
                    || declaration.name != "atomicArrayOfNulls"
                {
                    return None;
                }
                args.as_slice()
            }
            _ => return None,
        };
        match size {
            &[size] => Some((statement, size)),
            _ => None,
        }
    })
}

/// Replace one atomic array property by its `java.util.concurrent.atomic` array and the getter
/// every operation on its elements calls.
pub(super) fn lower_declaration(ir: &mut IrFile, atomic: &JvmAtomic) -> LoweredUpdater {
    let class = atomic.class;
    let owner = ir.classes[class as usize].fq_name;
    let declared = ir.classes[class as usize].properties[atomic.property].clone();
    let field = declared
        .backing_field
        .expect("a recorded atomic array has a backing field");
    let array_class = ExtensionHandler::Array.class(atomic.value);
    let array_ty = Ty::obj_name(array_class);

    let storage = &mut ir.classes[class as usize].fields[field as usize];
    storage.ty = array_ty;
    storage.flags = storage.flags.with_compiler_generated(true);
    // `new AtomicIntegerArray(size)`. kotlinc's transform stores it in a new statement with no
    // source position, so the initializer's line is the size's own.
    let (store, size) = atomic.initializer;
    let created = ir.new_external_name(array_class, "(I)V", vec![size]);
    let receiver = match &mut ir.exprs[store as usize] {
        IrExpr::SetField {
            receiver, value, ..
        } => {
            *value = created;
            Some(*receiver)
        }
        _ => None,
    };
    let store_line = ir.take_statement_line(store);
    ir.clear_position(store);
    if let Some(receiver) = receiver {
        ir.clear_position(receiver);
    }
    if let (Some(line), None) = (store_line, ir.statement_line(size)) {
        ir.set_statement_line(size, line);
    }

    let private_getter = declared.visibility == Visibility::Private;
    let getter = {
        let this = ir.add_expr(IrExpr::GetValue(0));
        let read = ir.add_expr(IrExpr::GetField {
            receiver: this,
            class,
            index: field,
        });
        let body = returned(ir, Some(read));
        member(
            ir,
            owner,
            accessor_name("get", &declared.name),
            vec![],
            array_ty,
            body,
        )
    };
    ir.facts_mut(getter).source_order = Some(declared.source_order);
    ir.set_method_visibility(getter, declared.visibility);
    ir.classes[class as usize].methods.push(getter);
    publish(ir, owner, getter, vec![]);
    // The atomic array stays the class's declaration, which its metadata describes with no JVM
    // signature; its storage becomes a generated property's synthetic field, which the generated
    // getter returns.
    ir.classes[class as usize].properties[atomic.property].backing_field = None;
    let mut array = declared;
    array.ty = array_ty;
    array.initializer = None;
    array.backing_field = Some(field);
    array.getter = Some(getter);
    array.modifiers.declared_getter = true;
    ir.classes[class as usize].properties.push(array);
    LoweredUpdater {
        class,
        getter,
        private_getter,
        value: atomic.value,
        handler: ExtensionHandler::Array,
    }
}
