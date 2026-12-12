//! The classifier a bare class literal of a generic classifier denotes.
//!
//! `H::class` for `class H<T>` is `KClass<H<*>>`: kotlinc star-projects every type parameter the
//! classifier declares, its own and those it captures from an enclosing `inner` chain, so
//! `H::class.java` is `Class<H<*>>`. The raw `H` is not a Kotlin type.

use super::ExprLowering;
use crate::libraries::LibraryType;
use crate::types::{Ty, TyKind, TypeName};

impl ExprLowering {
    /// The classifier and represented type of a checked compile-time class literal.
    pub(super) fn class_literal_constant(&self) -> Option<(TypeName, Ty)> {
        let Self::ClassLiteral {
            unbound: Some(ty),
            bare_array,
        } = self
        else {
            return None;
        };
        let ty = if *bare_array {
            Ty::obj_name(crate::types::wk::array())
        } else {
            crate::types::stored_value_ty(*ty)
        };
        Some((ty.kotlin_class_internal()?, ty))
    }
}

/// `receiver`, the unbound left-hand side of a class literal, star-projected over the type
/// parameters `classifier` declares when it was written without type arguments. Each star keeps
/// the parameter's declared upper bound, as a written `H<*>` does.
pub(super) fn star_projected_class_literal_receiver(receiver: Ty, classifier: &LibraryType) -> Ty {
    let Some((internal, [])) = receiver.obj_parts() else {
        return receiver;
    };
    // A bare `Array::class` is its own language feature (`BareArrayClassLiteral`).
    if receiver.is_reference_array() {
        return receiver;
    }
    super::star_projected_classifier::star_projected_classifier(internal, classifier)
}

/// Parameterize the reflection class with the type represented by the checked receiver.
pub(super) fn class_literal_type(
    base: Ty,
    receiver: Ty,
    unbound: bool,
    dnn_reified_parameter: bool,
) -> Option<Ty> {
    let represented = if unbound {
        if dnn_reified_parameter {
            receiver.marked_definitely_not_null()
        } else {
            receiver
        }
    } else {
        if !receiver.is_reference() && !receiver.is_builtin_scalar() {
            return None;
        }
        // A value's runtime class may be a proper subtype of its static type.
        Ty::out_projection(receiver.non_null())
    };
    Some(match base.kind() {
        TyKind::Obj(internal, args) if args.is_empty() => {
            Ty::obj_args_name(internal, &[represented])
        }
        _ => base,
    })
}
