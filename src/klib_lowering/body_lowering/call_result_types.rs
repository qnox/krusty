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
    variance: &dyn Fn(crate::types::TypeName, usize) -> Option<crate::types::TypeVariance>,
    same_type: impl Fn(Ty, Ty) -> bool,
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
        || out_projected_arguments(applied, serialized, variance, &same_type).is_some()
    {
        Ok(serialized)
    } else {
        Err(mismatch("a call is typed apart from its callee's result"))
    }
}

/// What kotlinc writes for a result whose class arguments it approximated upward: each invariant
/// argument it could not keep exactly is the `out` projection of the argument the applied result
/// has. The applied result with exactly those arguments projected is `serialized`; `None` when
/// `serialized` is not that application.
pub(super) fn out_projected_arguments(
    applied: Ty,
    serialized: Ty,
    variance: &dyn Fn(crate::types::TypeName, usize) -> Option<crate::types::TypeVariance>,
    same_type: &dyn Fn(Ty, Ty) -> bool,
) -> Option<Ty> {
    use crate::types::TypeVariance;
    match (applied.kind(), serialized.kind()) {
        (TyKind::Nullable(applied), TyKind::Nullable(written)) => {
            out_projected_arguments(applied, written, variance, same_type).map(|_| serialized)
        }
        (TyKind::Obj(owner, applied), TyKind::Obj(serialized_owner, written_arguments))
            if owner == serialized_owner && applied.len() == written_arguments.len() =>
        {
            let mut projected = false;
            for (index, (&exact, &written)) in applied.iter().zip(&written_arguments).enumerate() {
                if same_type(exact, written) {
                    continue;
                }
                match written.kind() {
                    TyKind::OutProjection(inner)
                        if !matches!(
                            exact.kind(),
                            TyKind::InProjection(_)
                                | TyKind::OutProjection(_)
                                | TyKind::StarProjection(_)
                        ) && variance(owner, index) == Some(TypeVariance::Invariant)
                            && same_type(exact, inner) =>
                    {
                        projected = true;
                    }
                    _ => return None,
                }
            }
            projected.then_some(serialized)
        }
        _ => None,
    }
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
    fn a_result_projects_only_its_invariant_arguments_it_has_exactly() {
        use crate::types::{type_name, TypeVariance};
        let holder = type_name("fixture/Holder");
        let source = type_name("fixture/Source");
        let variance = |owner: crate::types::TypeName, _: usize| {
            if owner == source {
                Some(TypeVariance::Out)
            } else if owner == holder {
                Some(TypeVariance::Invariant)
            } else {
                None
            }
        };
        let exact_type = |left, right| left == right;
        let any = Ty::nullable(Ty::obj("kotlin/Any"));
        let applied = Ty::obj_args_name(holder, &[any]);
        let projected = Ty::obj_args_name(holder, &[Ty::out_projection(any)]);
        assert_eq!(
            out_projected_arguments(applied, projected, &variance, &exact_type),
            Some(projected),
        );
        assert_eq!(
            out_projected_arguments(
                Ty::nullable(applied),
                Ty::nullable(projected),
                &variance,
                &exact_type
            ),
            Some(Ty::nullable(projected)),
        );
        // Nothing projected, another argument, and a covariant parameter are not approximations.
        assert_eq!(
            out_projected_arguments(applied, applied, &variance, &exact_type),
            None
        );
        assert_eq!(
            checked_call_result(applied, &[], applied, projected, &variance, exact_type),
            Ok(projected),
        );
        let other = Ty::obj_args_name(holder, &[Ty::out_projection(Ty::String)]);
        assert_eq!(
            out_projected_arguments(applied, other, &variance, &exact_type),
            None
        );
        assert_eq!(
            checked_call_result(applied, &[], applied, other, &variance, exact_type),
            Err(KlibBodyDeclineReason::SignatureMismatch(
                "a call is typed apart from its callee's result".to_owned()
            )),
        );
        let covariant = Ty::obj_args_name(source, &[any]);
        let covariant_projected = Ty::obj_args_name(source, &[Ty::out_projection(any)]);
        assert_eq!(
            out_projected_arguments(covariant, covariant_projected, &variance, &exact_type),
            None,
        );
    }

    #[test]
    fn a_result_projection_requires_known_invariance_and_an_unprojected_argument() {
        use crate::types::{type_name, TypeVariance};
        let holder = type_name("fixture/Holder");
        let applied = Ty::obj_args_name(holder, &[Ty::String]);
        let projected = Ty::obj_args_name(holder, &[Ty::out_projection(Ty::String)]);
        let exact_type = |left, right| left == right;
        let disagreement = Err(KlibBodyDeclineReason::SignatureMismatch(
            "a call is typed apart from its callee's result".to_owned(),
        ));
        for declared in [None, Some(TypeVariance::In), Some(TypeVariance::Out)] {
            let variance = |_, _| declared;
            assert_eq!(
                out_projected_arguments(applied, projected, &variance, &exact_type),
                None,
            );
            assert_eq!(
                checked_call_result(applied, &[], applied, projected, &variance, exact_type),
                disagreement,
            );
        }
        let invariant = |_, _| Some(TypeVariance::Invariant);
        for argument in [
            Ty::in_projection(Ty::String),
            Ty::out_projection(Ty::String),
            Ty::star_projection(Ty::String),
        ] {
            let applied = Ty::obj_args_name(holder, &[argument]);
            let nested = Ty::obj_args_name(holder, &[Ty::out_projection(argument)]);
            assert_eq!(
                out_projected_arguments(applied, nested, &invariant, &exact_type),
                None,
            );
            assert_eq!(
                checked_call_result(applied, &[], applied, nested, &invariant, exact_type),
                disagreement,
            );
        }
    }

    #[test]
    fn an_erased_receiver_can_only_represent_its_declared_class_formal() {
        let class_formals = ["fixture.Cell.E".to_owned()];
        let class_formal = Ty::ty_param(&class_formals[0], Ty::String);
        let method_formal = Ty::ty_param("fixture.Cell.read.E", Ty::String);
        let caller_formal = Ty::ty_param("fixture.Holder.E", Ty::String);
        let exact_type = |left, right| left == right;
        let variance = |_, _| Some(crate::types::TypeVariance::Invariant);

        assert_eq!(
            checked_call_result(
                class_formal,
                &class_formals,
                Ty::String,
                caller_formal,
                &variance,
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
                    &variance,
                    exact_type,
                ),
                disagreement,
            );
        }
        assert_eq!(
            checked_call_result(
                class_formal,
                &[],
                Ty::String,
                caller_formal,
                &variance,
                exact_type
            ),
            disagreement,
        );
        assert_eq!(
            checked_call_result(
                class_formal,
                &class_formals,
                Ty::Int,
                caller_formal,
                &variance,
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
                &variance,
                exact_type
            ),
            Ok(Ty::String),
        );
    }
}
