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
    approximated: Option<Ty>,
    serialized: Ty,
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
        || approximated.is_some_and(|approximated| same_type(approximated, serialized))
    {
        Ok(serialized)
    } else {
        Err(mismatch("a call is typed apart from its callee's result"))
    }
}

/// Where a type is read relative to the call's result: as the result itself or something it
/// produces (`Out`), as something it consumes (`In`), or as an argument of an invariant parameter.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Position {
    Out,
    In,
}

/// What kotlinc writes for the result of a call through a receiver whose class arguments are stars:
/// each captured formal is approximated by its bound where the result produces it, by `Nothing`
/// where it consumes it, and an invariant argument that names one is an `out` projection of that
/// approximation. A consumed formal that is itself an argument reads as the star of that slot, and a
/// consumed class application with an invariant argument that names one is `Nothing`, which no
/// application of the class is a subtype of. `None` for a shape the approximation does not decide.
pub(super) fn approximated_capture(
    declared: Ty,
    captured: &[String],
    variance: &dyn Fn(crate::types::TypeName, usize) -> crate::types::TypeVariance,
) -> Option<Ty> {
    approximate(declared, captured, variance, Position::Out)
}

fn names_captured(ty: Ty, captured: &[String]) -> bool {
    match ty.kind() {
        TyKind::TyParam(name, _) => captured.iter().any(|formal| formal == name.as_str()),
        TyKind::Nullable(inner) => names_captured(inner, captured),
        TyKind::Obj(_, arguments) => arguments
            .iter()
            .any(|&argument| names_captured(argument, captured)),
        TyKind::Fun(signature) => {
            signature
                .params
                .iter()
                .any(|&param| names_captured(param, captured))
                || names_captured(signature.ret, captured)
        }
        TyKind::InProjection(inner)
        | TyKind::OutProjection(inner)
        | TyKind::StarProjection(inner) => names_captured(inner, captured),
        _ => false,
    }
}

fn approximate(
    ty: Ty,
    captured: &[String],
    variance: &dyn Fn(crate::types::TypeName, usize) -> crate::types::TypeVariance,
    position: Position,
) -> Option<Ty> {
    use crate::types::TypeVariance;
    if !names_captured(ty, captured) {
        return Some(ty);
    }
    match ty.kind() {
        TyKind::TyParam(_, bound) => Some(match position {
            Position::Out => bound,
            Position::In => Ty::Nothing,
        }),
        TyKind::Nullable(inner) => {
            approximate(inner, captured, variance, position).map(Ty::nullable)
        }
        TyKind::Obj(owner, arguments) => {
            let mut approximated = Vec::with_capacity(arguments.len());
            for (index, &argument) in arguments.iter().enumerate() {
                let declared = variance(owner, index);
                if position == Position::In
                    && declared == TypeVariance::Invariant
                    && names_captured(argument, captured)
                {
                    return Some(Ty::Nothing);
                }
                let direct = matches!(argument.kind(), TyKind::TyParam(name, _)
                    if captured.iter().any(|formal| formal == name.as_str()));
                approximated.push(match (declared, position) {
                    _ if !names_captured(argument, captured) => argument,
                    (TypeVariance::Out, _) => approximate(argument, captured, variance, position)?,
                    (TypeVariance::In, Position::Out) if direct => {
                        let TyKind::TyParam(_, bound) = argument.kind() else {
                            return None;
                        };
                        Ty::star_projection(Ty::nullable(bound))
                    }
                    (TypeVariance::In, _) => {
                        approximate(argument, captured, variance, flipped(position))?
                    }
                    (TypeVariance::Invariant, Position::Out) => Ty::out_projection(approximate(
                        argument,
                        captured,
                        variance,
                        Position::Out,
                    )?),
                    (TypeVariance::Invariant, Position::In) => return None,
                });
            }
            Some(Ty::obj_args_name(owner, &approximated))
        }
        TyKind::Fun(signature) => {
            let mut params = Vec::with_capacity(signature.params.len());
            for &param in &signature.params {
                let direct = matches!(param.kind(), TyKind::TyParam(name, _)
                    if captured.iter().any(|formal| formal == name.as_str()));
                params.push(match (direct, position) {
                    (true, Position::Out) => {
                        let TyKind::TyParam(_, bound) = param.kind() else {
                            return None;
                        };
                        Ty::star_projection(Ty::nullable(bound))
                    }
                    _ => approximate(param, captured, variance, flipped(position))?,
                });
            }
            let ret = approximate(signature.ret, captured, variance, position)?;
            Some(Ty::fun_annotated(
                params,
                ret,
                signature.context_count,
                signature.has_receiver,
                signature.suspend,
                signature.annotations.clone(),
            ))
        }
        _ => None,
    }
}

fn flipped(position: Position) -> Position {
    match position {
        Position::Out => Position::In,
        Position::In => Position::Out,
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
                None,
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
                    None,
                    caller_formal,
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
                None,
                caller_formal,
                exact_type
            ),
            disagreement,
        );
        assert_eq!(
            checked_call_result(
                class_formal,
                &class_formals,
                Ty::Int,
                None,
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
                None,
                Ty::String,
                exact_type
            ),
            Ok(Ty::String),
        );
    }
}
