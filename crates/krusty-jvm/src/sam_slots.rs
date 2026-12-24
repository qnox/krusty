//! The erased JVM slots a class implementing a functional interface answers for its method.
//!
//! A class converted from a lambda or a function value implements the interface method with the
//! shape its own types give. Every declaration that method overrides keeps its own erased
//! descriptor, and kotlinc bridges each one the class's method does not already wear: the
//! interface's declared slot, and the slot of every other declaration in the override family the
//! checker froze (a generic parent's member, a function type's `invoke`).

use krusty::ir::{IrSamMethod, IrSamTarget};
use krusty::types::Ty;

/// The physical continuation parameter of a suspend method declared by `method`. A suspend function
/// type's `invoke` is the numbered `FunctionN.invoke` whose last parameter is an erased type
/// parameter, so its slot is `Object`; any other suspend declaration takes the `Continuation`.
pub(crate) fn continuation_slot(method: Option<IrSamMethod>) -> Ty {
    if method == Some(IrSamMethod::FunctionTypeInvoke) {
        Ty::obj("java/lang/Object")
    } else {
        Ty::obj("kotlin/coroutines/Continuation")
    }
}

/// The erased slots of the declarations of `target`'s override family other than its own method,
/// as the checker froze them: a generic parent's member, a function type's `invoke`. Both
/// realizations of a SAM conversion bridge exactly these, the class strategies as methods and
/// `altMetafactory` as the call site's bridge list. `erase_parameters` and `erase_result` map a
/// declaration's semantic types to the caller's slot types. A suspend declaration takes its
/// continuation after the value parameters and returns `Object`.
pub(crate) fn family_slots(
    target: &IrSamTarget,
    erase_parameters: impl Fn(&[Ty]) -> Vec<Ty>,
    erase_result: impl Fn(Ty) -> Ty,
) -> Vec<(Vec<Ty>, Ty)> {
    let mut slots: Vec<(Vec<Ty>, Ty)> = Vec::new();
    for frame in crate::override_results::sam_family_frames(target) {
        let mut parameters = erase_parameters(&frame.parameters);
        let mut result = erase_result(frame.result);
        if target.suspend {
            parameters.push(continuation_slot(frame.method));
            result = Ty::obj("java/lang/Object");
        }
        let slot = (parameters, result);
        if !slots.contains(&slot) {
            slots.push(slot);
        }
    }
    slots
}
