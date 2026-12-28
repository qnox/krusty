//! `kotlin.isInitialized`, the extension property of `KProperty0<*>` that tests whether a
//! `lateinit` property is assigned.
//!
//! kotlinc compiles `::property.isInitialized` to a null check of the property's backing field:
//! no `KProperty` value exists. Body lowering does the same for a reference to a property of the
//! class whose member it lowers, as the source frontend does: the call is the raw field read
//! compared with null, and the reference designates the field instead of being evaluated.

use crate::libraries::{ExternalCallableKind, KlibBodyCallable, KlibDeclarationSignature};
use crate::types::{Ty, TyKind};

/// Whether `selected` is the `isInitialized` getter of the `kotlin` package: the `Boolean`
/// property of a `KProperty0` at a star projection.
pub(crate) fn authenticate(selected: KlibBodyCallable<'_>) -> bool {
    let KlibDeclarationSignature::Accessor(signature) = selected.signature() else {
        return false;
    };
    let property = signature.property();
    let is_property_at_star = |receiver: Ty| {
        !receiver.is_nullable()
            && receiver
                .obj_internal()
                .is_some_and(|owner| owner.matches("kotlin/reflect/KProperty0"))
            && matches!(receiver.type_args(), [projection]
                if matches!(projection.kind(), TyKind::StarProjection(_)))
    };
    property.package().segments() == ["kotlin"]
        && property.declaration().segments() == ["isInitialized"]
        && selected.kind() == ExternalCallableKind::Extension
        && selected.ret() == Ty::Boolean
        && matches!(selected.params(), [receiver] if is_property_at_star(*receiver))
}
