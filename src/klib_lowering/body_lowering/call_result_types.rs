//! The type a serialized call has.
//!
//! A call's type is its callee's result type with the call's type arguments substituted. A
//! producer may serialize the result type unsubstituted instead: atomicfu's Native field
//! intrinsic calls in KLIBs produced before Kotlin 2.4 are typed by the intrinsic's own `T`, as
//! kotlinx-coroutines' published KLIBs show. Such a call is typed by that parameter's argument,
//! which is the type a later producer serializes.

use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrMemberAccess, KlibIrNullability, KlibIrType, KlibIrTypeId,
};
use crate::metadata::klib_ir::KlibIrSignature;

/// The serialized type that types a call of `access` serialized with the type `ty`: the call's
/// type argument when `ty` is exactly the callee's own type parameter, and `ty` otherwise.
pub(super) fn call_result_type(
    arena: &KlibIrArena,
    ty: KlibIrTypeId,
    access: &KlibIrMemberAccess,
) -> KlibIrTypeId {
    let KlibIrType::Simple {
        classifier,
        nullability: KlibIrNullability::NotSpecified,
        ..
    } = arena.ty(ty)
    else {
        return ty;
    };
    let (KlibIrSignature::TypeParameter { owner, index }, KlibIrSignature::Public(callee)) =
        (&classifier.signature, &access.symbol.signature)
    else {
        return ty;
    };
    if owner != callee {
        return ty;
    }
    usize::try_from(*index)
        .ok()
        .and_then(|index| access.type_arguments.get(index).copied().flatten())
        .unwrap_or(ty)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metadata::id_signature::KlibPublicIdSignature;
    use crate::metadata::klib_ir::tree::{KlibIrArguments, KlibIrTypeArgument};
    use crate::metadata::klib_ir::{KlibIrSymbol, KlibIrSymbolKind};

    fn signature(name: &str) -> KlibPublicIdSignature {
        KlibPublicIdSignature::classifier(crate::types::type_name(name))
    }

    fn simple(
        arena: &mut KlibIrArena,
        kind: KlibIrSymbolKind,
        signature: KlibIrSignature,
        nullability: KlibIrNullability,
    ) -> KlibIrTypeId {
        arena.push_type(KlibIrType::Simple {
            classifier: KlibIrSymbol { kind, signature },
            nullability,
            arguments: Vec::<KlibIrTypeArgument>::new(),
            annotations: Vec::new(),
            abbreviation: None,
        })
    }

    fn formal(
        arena: &mut KlibIrArena,
        owner: &str,
        nullability: KlibIrNullability,
    ) -> KlibIrTypeId {
        simple(
            arena,
            KlibIrSymbolKind::TypeParameter,
            KlibIrSignature::TypeParameter {
                owner: signature(owner),
                index: 0,
            },
            nullability,
        )
    }

    fn call(callee: &str, type_arguments: Vec<Option<KlibIrTypeId>>) -> KlibIrMemberAccess {
        KlibIrMemberAccess {
            symbol: KlibIrSymbol {
                kind: KlibIrSymbolKind::Function,
                signature: KlibIrSignature::Public(signature(callee)),
            },
            arguments: KlibIrArguments::Flat(Vec::new()),
            type_arguments,
            origin: None,
        }
    }

    const INTRINSIC: &str = "kotlin/concurrent/atomicGetField";

    fn any(arena: &mut KlibIrArena) -> KlibIrTypeId {
        simple(
            arena,
            KlibIrSymbolKind::Class,
            KlibIrSignature::Public(signature("kotlin/Any")),
            KlibIrNullability::MarkedNullable,
        )
    }

    #[test]
    fn a_call_typed_by_its_callee_formal_is_typed_by_the_formal_argument() {
        let mut arena = KlibIrArena::default();
        let argument = any(&mut arena);
        let unsubstituted = formal(&mut arena, INTRINSIC, KlibIrNullability::NotSpecified);
        let access = call(INTRINSIC, vec![Some(argument)]);
        assert_eq!(call_result_type(&arena, unsubstituted, &access), argument);
    }

    #[test]
    fn a_substituted_call_type_is_read_as_serialized() {
        let mut arena = KlibIrArena::default();
        let argument = any(&mut arena);
        let access = call(INTRINSIC, vec![Some(argument)]);
        assert_eq!(call_result_type(&arena, argument, &access), argument);
    }

    #[test]
    fn another_declaration_formal_or_a_marked_one_is_read_as_serialized() {
        let mut arena = KlibIrArena::default();
        let argument = any(&mut arena);
        let access = call(INTRINSIC, vec![Some(argument)]);
        let foreign = formal(&mut arena, "demo/Box", KlibIrNullability::NotSpecified);
        assert_eq!(call_result_type(&arena, foreign, &access), foreign);
        let nullable = formal(&mut arena, INTRINSIC, KlibIrNullability::MarkedNullable);
        assert_eq!(call_result_type(&arena, nullable, &access), nullable);
    }

    #[test]
    fn a_callee_formal_the_call_does_not_apply_is_read_as_serialized() {
        let mut arena = KlibIrArena::default();
        let unsubstituted = formal(&mut arena, INTRINSIC, KlibIrNullability::NotSpecified);
        let access = call(INTRINSIC, vec![None]);
        assert_eq!(
            call_result_type(&arena, unsubstituted, &access),
            unsubstituted
        );
    }
}
