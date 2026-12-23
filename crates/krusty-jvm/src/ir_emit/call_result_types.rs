//! How a call's declared return type shapes the JVM stack: whether a `Nothing` result diverges and
//! how many words the result occupies.

use super::{ir_ty_to_jvm, slot_words};
use krusty::types::{Ty, TyKind};

/// Normalize a call's return JVM-type: a Kotlin `Nothing` is carried as an object whose JVM mapping is
/// `java/lang/Void` (the descriptor the front end emits for it). Collapse that to the `Ty::Nothing`
/// bottom variant so `diverges`/`value_ty_of_when` see the call never returns — a `Static`/`Virtual`
/// callee already gets this from its `)Ljava/lang/Void;` descriptor; a `Local`/`CrossFile`/method callee
/// reads the IR `ret` directly and needs the same normalization (else a `Nothing`-returning call's value
/// is wrongly merged/popped, e.g. an `exit()` branch of an `if` ⇒ inconsistent stackmap frames).
/// Whether an IR return type is the NON-nullable bottom type `Nothing` (so a call to it never returns and
/// must be terminated). A `Nothing?` return is NULLABLE — it can yield `null` (`fun f(): Nothing? { … return
/// null … }`) — and must NOT be treated as diverging; the JVM descriptor erases the `?` (both are `Void`),
/// so the nullability is checked on the IR type before it is erased by `ir_ty_to_jvm`.
fn ret_is_nothing(ret: &Ty) -> bool {
    !ret.is_nullable() && norm_nothing(ir_ty_to_jvm(ret)) == Ty::Nothing
}

/// Exact JVM stack effect of a call result described by a semantic IR return. `Nothing` has no
/// language value, but its method descriptor returns `java/lang/Void` and therefore contributes one
/// physical word until the enclosing bottom-completion wrapper discards it.
pub(super) fn physical_call_result_words(ret: Ty) -> i32 {
    if ret_is_nothing(&ret) {
        1
    } else {
        slot_words(ret) as i32
    }
}

/// The JVM `Ty` a call to a function with IR return `ret` leaves on the stack: the `Ty::Nothing` bottom
/// for a NON-nullable `Nothing` return (no value — the call diverges), else the erased reference/value
/// type. A `Nothing?` return is a real nullable reference (`Void`, 1 slot) that yields `null`, so it must
/// NOT collapse to `Nothing` (that would mis-size discards and mis-flag it as diverging).
pub(super) fn call_ret_ty(ret: &Ty) -> Ty {
    if ret_is_nothing(ret) {
        Ty::Nothing
    } else {
        ir_ty_to_jvm(ret)
    }
}

fn norm_nothing(t: Ty) -> Ty {
    match t.kind() {
        TyKind::Obj(n, _)
            if krusty::jvm::jvm_class_map::type_name_maps_to_jvm_internal(n, "java/lang/Void") =>
        {
            Ty::Nothing
        }
        _ => t,
    }
}
