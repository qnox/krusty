//! What a static slot holds: the storage realization of a value-class static, and the boundary of a
//! write into a static declared as anything else.

use krusty::ir::{ExprId, IrFile};
use krusty::types::Ty;

use super::constructor_bodies::SlotTypes;
use super::{accessor_names, box_tail, erase, Under};

fn is_value_class(declared: Ty, under: &Under) -> bool {
    declared
        .non_null()
        .obj_internal()
        .is_some_and(|name| under.contains_key(&name))
}

/// The declared type a write into static `index` is adapted to, when the slot is not of a value
/// class itself: a value class written into `Any` or an interface is boxed. A value-class static
/// is realized with its storage by [`realize`].
pub(super) fn supertype_slot(ir: &IrFile, index: u32, under: &Under) -> Option<Ty> {
    let declared = ir.statics.get(index as usize)?.ty;
    (!is_value_class(declared, under)).then_some(declared)
}

/// Each static initializer stored into a supertype slot: its body's slot types, the stored root and
/// the declared type it is adapted to, shaped like a constructor delegation's arguments.
pub(super) fn initializer_stores<'a>(
    ir: &'a IrFile,
    slots: &'a [SlotTypes],
    under: &'a Under,
) -> impl Iterator<Item = (&'a SlotTypes, &'a [ExprId], &'a [Ty])> {
    ir.statics
        .iter()
        .zip(slots)
        .filter(|(property, _)| !is_value_class(property.ty, under))
        .map(|(property, slots)| {
            let declared = std::slice::from_ref(&property.ty);
            (slots, property.init.as_slice(), declared)
        })
}

/// Execute the storage realization of value-class statics. A facade property marked erased takes
/// the carrier; every other value-class-typed static keeps the boxed field (`box_tail` only boxes
/// an unboxed `constructor-impl`/`unbox-impl` tail). Facade setter mangling covers every value
/// class in `callable_under` (built-in unsigned types included): a value-class parameter always
/// contributes to the JVM setter name even when storage stays boxed or natively carried.
pub(super) fn realize(ir: &mut IrFile, under: &Under, callable_under: &Under) {
    for index in 0..ir.statics.len() {
        let declared = ir.statics[index].ty;
        if let Some(class) = declared
            .non_null()
            .obj_internal()
            .filter(|name| under.contains_key(name))
        {
            let erased = ir.statics[index].erased_declared_ty.is_some();
            if let Some(root) = ir.statics[index].init.filter(|_| !erased) {
                box_tail(ir, root, class);
            }
            if erased {
                ir.statics[index].ty = erase(&declared, under);
            }
        }
        accessor_names::stamp_facade_setter(ir, index as u32, declared, callable_under);
    }
}
