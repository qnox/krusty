//! The type a serialized call has.
//!
//! A call's type is its callee's result type with the call's type arguments substituted. A
//! producer may serialize the result type unsubstituted instead: atomicfu's Native transformation
//! in KLIBs produced before Kotlin 2.4 types its field intrinsic calls by the intrinsic's own `T`
//! and its generated copies of inline functions by their own formals (`SegmentOrClosed<S>`), as
//! kotlinx-coroutines' published KLIBs show. Such a call is typed by those parameters' arguments,
//! which is the type a later producer serializes.

use super::{mismatch, BodyLowering, Lowered};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrMemberAccess, KlibIrType, KlibIrTypeArgument, KlibIrTypeId,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbol, KlibIrSymbolKind};
use crate::types::{Ty, TyKind};

/// A serialized result must agree with the applied result. A legacy atomic read erases the
/// receiver's class arguments, so it can also carry a written formal at its bound when the
/// callee itself declares the result as one of those class formals.
pub(super) fn checked_call_result(
    declared: Ty,
    erased_receiver_formals: &[String],
    applied: Ty,
    serialized: Ty,
    same_type: impl FnOnce(Ty, Ty) -> bool,
) -> Lowered<Ty> {
    let erased_class_formal = match declared.kind() {
        TyKind::TyParam(formal, _) => erased_receiver_formals
            .iter()
            .any(|identity| identity == formal.as_str()),
        _ => false,
    };
    if (erased_class_formal
        && matches!(serialized.kind(), TyKind::TyParam(_, bound) if bound == applied))
        || same_type(applied, serialized)
        || writes_arguments_as_one_representation(applied, serialized)
    {
        Ok(serialized)
    } else {
        Err(mismatch("a call is typed apart from its callee's result"))
    }
}

/// Whether `serialized` is `applied` with its type arguments written as the same representation:
/// the nullability of an argument dropped (`arrayOfNulls<String>(n)` answers `Array<String?>`,
/// which the inlined `Array(n) { ... }` constructor serializes as the `Array<String>` it is read
/// as once its elements are stored), or an argument projected out (a star-captured `KClass<*>`
/// passed for `getContextual<T>(KClass<T>)` leaves `KSerializer<out Any>?` for the applied
/// `KSerializer<Any>?`), or an argument starred (the serialization plugin's `serializer(vararg)`
/// answers its `KSerializer<*>` with the object's own `KSerializer<JsonNull>`). None changes the
/// value's representation.
fn writes_arguments_as_one_representation(applied: Ty, serialized: Ty) -> bool {
    if applied.is_nullable() != serialized.is_nullable() {
        return false;
    }
    let (TyKind::Obj(applied_name, applied_arguments), TyKind::Obj(name, arguments)) =
        (applied.non_null().kind(), serialized.non_null().kind())
    else {
        return false;
    };
    applied_name == name
        && applied_arguments.len() == arguments.len()
        && applied_arguments
            .iter()
            .zip(arguments.iter())
            .all(|(left, right)| {
                left == right
                    || (left.is_nullable() && left.non_null() == *right)
                    || matches!(right.kind(), TyKind::OutProjection(inner) if inner == *left)
                    || matches!(right.kind(), TyKind::StarProjection(_))
            })
}

/// Whether `ty` names, at any depth, a type parameter of the declaration `callee`.
fn names_formal_of(arena: &KlibIrArena, ty: KlibIrTypeId, callee: &KlibPublicIdSignature) -> bool {
    let KlibIrType::Simple {
        classifier,
        arguments,
        ..
    } = arena.ty(ty)
    else {
        return false;
    };
    matches!(&classifier.signature, KlibIrSignature::TypeParameter { owner, .. } if owner == callee)
        || arguments.iter().any(|argument| match argument {
            KlibIrTypeArgument::Type { ty, .. } => names_formal_of(arena, *ty, callee),
            KlibIrTypeArgument::Star => false,
        })
}

impl BodyLowering<'_> {
    /// The semantic type of a call of `access` serialized with the type `ty`. Each type parameter
    /// of the callee that `ty` names, and that the body does not declare itself, is read as the
    /// argument the call applies to it, as the substituted type is; every other type is read as
    /// serialized.
    pub(super) fn call_result_semantic(
        &self,
        arena: &KlibIrArena,
        ty: KlibIrTypeId,
        access: &KlibIrMemberAccess,
    ) -> Lowered<Ty> {
        let KlibIrSignature::Public(callee) = &access.symbol.signature else {
            return self.semantic(ty);
        };
        if !names_formal_of(arena, ty, callee) {
            return self.semantic(ty);
        }
        let mut types = self.types.clone();
        for (index, argument) in access.type_arguments.iter().enumerate() {
            let (Some(argument), Ok(index)) = (argument, u32::try_from(index)) else {
                continue;
            };
            let formal = KlibIrSymbol {
                kind: KlibIrSymbolKind::TypeParameter,
                signature: KlibIrSignature::TypeParameter {
                    owner: callee.clone(),
                    index,
                },
            };
            // A formal the body declares is the argument's own name for it: a call of the body
            // itself names its formals unchanged, and the argument is already in terms of them.
            if types.binds(&formal) && !types.binds_erasure(&formal) {
                continue;
            }
            types.bind(&formal, self.semantic(*argument)?);
        }
        super::super::klib_types::semantic_type_in(arena, &types, ty, &|signature| {
            self.linker.local_class(signature)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::klib_lowering::KlibBodyDeclineReason;

    #[test]
    fn an_erased_receiver_can_only_represent_its_declared_class_formal() {
        let class_formals = ["fixture.Cell.E".to_owned()];
        let class_formal = Ty::ty_param(&class_formals[0], Ty::String);
        let method_formal = Ty::ty_param("fixture.Cell.read.E", Ty::String);
        let caller_formal = Ty::ty_param("fixture.Holder.E", Ty::String);
        let exact_type = |left, right| left == right;

        assert_eq!(
            checked_call_result(
                class_formal,
                &class_formals,
                Ty::String,
                caller_formal,
                exact_type,
            ),
            Ok(caller_formal),
        );
        let disagreement = Err(KlibBodyDeclineReason::SignatureMismatch(
            "a call is typed apart from its callee's result".to_owned(),
        ));
        for declared in [Ty::String, method_formal] {
            assert_eq!(
                checked_call_result(
                    declared,
                    &class_formals,
                    Ty::String,
                    caller_formal,
                    exact_type,
                ),
                disagreement,
            );
        }
        assert_eq!(
            checked_call_result(class_formal, &[], Ty::String, caller_formal, exact_type),
            disagreement,
        );
        assert_eq!(
            checked_call_result(
                class_formal,
                &class_formals,
                Ty::Int,
                caller_formal,
                exact_type,
            ),
            disagreement,
        );
        assert_eq!(
            checked_call_result(
                Ty::String,
                &class_formals,
                Ty::String,
                Ty::String,
                exact_type
            ),
            Ok(Ty::String),
        );
    }

    #[test]
    fn a_call_may_write_its_arguments_as_the_same_representation() {
        let exact_type = |left, right| left == right;
        let result = |applied: Ty, serialized: Ty| {
            checked_call_result(applied, &[], applied, serialized, exact_type)
        };
        let disagreement = Err(KlibBodyDeclineReason::SignatureMismatch(
            "a call is typed apart from its callee's result".to_owned(),
        ));
        // `arrayOfNulls<String>` answers `Array<String?>`, serialized as `Array<String>`.
        let nullable_elements = Ty::obj_args("kotlin/Array", &[Ty::nullable(Ty::String)]);
        let elements = Ty::obj_args("kotlin/Array", &[Ty::String]);
        assert_eq!(result(nullable_elements, elements), Ok(elements));
        assert_eq!(result(elements, nullable_elements), disagreement);
        assert_eq!(
            result(Ty::obj_args("kotlin/Array", &[Ty::Int]), elements),
            disagreement
        );
        // A star-captured argument leaves the serialized result projected out.
        let any = Ty::obj("kotlin/Any");
        let applied = Ty::nullable(Ty::obj_args("fixture/Serializer", &[any]));
        let projected = Ty::nullable(Ty::obj_args(
            "fixture/Serializer",
            &[Ty::out_projection(any)],
        ));
        assert_eq!(result(applied, projected), Ok(projected));
        assert_eq!(
            result(applied, projected.non_null()),
            disagreement,
            "a nullable result stays nullable"
        );
        assert_eq!(
            result(Ty::obj_args("fixture/Serializer", &[Ty::String]), projected),
            disagreement
        );
        // A starred argument leaves the serialized result starred, whatever the applied argument.
        let starred = Ty::obj_args(
            "fixture/Serializer",
            &[Ty::star_projection(Ty::nullable(any))],
        );
        let serializer = Ty::obj_args("fixture/Serializer", &[Ty::String]);
        assert_eq!(result(serializer, starred), Ok(starred));
        assert_eq!(result(Ty::nullable(serializer), starred), disagreement);
        assert_eq!(
            result(Ty::nullable(serializer), Ty::nullable(starred)),
            Ok(Ty::nullable(starred)),
        );
        assert_eq!(result(serializer, Ty::nullable(starred)), disagreement);
    }
}
