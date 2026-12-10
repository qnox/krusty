//! Normalized semantic declarations read from Kotlin builtin metadata.
//!
//! Providers may obtain these declarations from different containers, but realization is allowed
//! to inspect only this common semantic record: the qualified owner identity, the complete declared
//! signature, and declaration modifiers. JVM descriptors, KLIB table ordinals, and provider-local
//! handles are deliberately absent.

use crate::libraries::{FnKind, PropKind};
use crate::types::{SemanticCallRole, Ty, TypeName};

/// One exact builtin member declaration at a provider boundary.
///
/// The textual callable name is one component of the declaration, never its identity by itself.
/// Consumers must match the complete record; a later KLIB provider can construct the same record
/// only after its linkdata declaration has been joined to IR by the KLIB's stable `IdSignature`.
pub(crate) struct BuiltinMemberDeclaration<'a> {
    pub owner: TypeName,
    pub name: &'a str,
    pub params: &'a [Ty],
    pub ret: Ty,
    pub is_property: bool,
    pub is_operator: bool,
    pub is_infix: bool,
    pub annotations: &'a [TypeName],
}

/// One exact package-level Kotlin function after a provider has normalized its declaration.
///
/// The package is the source namespace, never a JVM file facade. Receivers and parameters are
/// semantic Kotlin types, and the receiver is not repeated in `params`.
#[derive(Clone, Copy)]
pub(crate) struct BuiltinFunctionDeclaration<'a> {
    pub package: TypeName,
    pub name: &'a str,
    pub kind: FnKind,
    pub receiver: Option<Ty>,
    pub params: &'a [Ty],
    pub ret: Ty,
    pub context_count: usize,
    pub type_parameter_count: usize,
    pub vararg: Option<usize>,
    pub is_suspend: bool,
    pub is_operator: bool,
    pub is_infix: bool,
}

/// One exact package-level Kotlin property after provider normalization.
pub(crate) struct BuiltinPropertyDeclaration<'a> {
    pub package: TypeName,
    pub name: &'a str,
    pub kind: PropKind,
    pub receiver: Option<Ty>,
    pub ty: Ty,
    pub context_count: usize,
    pub type_parameter_count: usize,
    pub mutable: bool,
}

/// The constant operation of a selected intrinsic Kotlin property.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum IntrinsicPropertyOperation {
    StringLength,
    EnumName,
    CallableReferenceName,
}

pub(crate) fn builtin_property_operation(
    declaration: &BuiltinMemberDeclaration<'_>,
) -> Option<IntrinsicPropertyOperation> {
    if !declaration.is_property
        || !declaration.params.is_empty()
        || declaration.is_operator
        || declaration.is_infix
    {
        return None;
    }
    use crate::types::wk;
    match (declaration.name, declaration.ret) {
        ("length", Ty::Int) if declaration.owner == wk::string() => {
            Some(IntrinsicPropertyOperation::StringLength)
        }
        ("name", Ty::String) if declaration.owner == wk::kotlin_enum() => {
            Some(IntrinsicPropertyOperation::EnumName)
        }
        ("name", Ty::String)
            if declaration.owner == crate::types::type_name("kotlin/reflect/KCallable") =>
        {
            Some(IntrinsicPropertyOperation::CallableReferenceName)
        }
        _ => None,
    }
}

/// `KProperty{n}` and `KMutableProperty{n}` identities by arity, interned once.
fn reflect_property_owners() -> &'static [(TypeName, u8, TypeName); 3] {
    static OWNERS: std::sync::OnceLock<[(TypeName, u8, TypeName); 3]> = std::sync::OnceLock::new();
    OWNERS.get_or_init(|| {
        [
            (
                crate::types::type_name("kotlin/reflect/KProperty0"),
                0,
                crate::types::type_name("kotlin/reflect/KMutableProperty0"),
            ),
            (
                crate::types::type_name("kotlin/reflect/KProperty1"),
                1,
                crate::types::type_name("kotlin/reflect/KMutableProperty1"),
            ),
            (
                crate::types::type_name("kotlin/reflect/KProperty2"),
                2,
                crate::types::type_name("kotlin/reflect/KMutableProperty2"),
            ),
        ]
    })
}

/// Backend-relevant language role of one exact builtin declaration.
///
/// Providers call this only after decoding the declaration's qualified owner and complete source
/// signature. Consumers receive the role beside stable declaration identity and never recognize a
/// builtin again from a call-site spelling or platform descriptor.
pub(crate) fn semantic_call_role(
    declaration: BuiltinMemberDeclaration<'_>,
) -> Option<SemanticCallRole> {
    if declaration.is_property {
        return Some(match builtin_property_operation(&declaration)? {
            IntrinsicPropertyOperation::StringLength => SemanticCallRole::KotlinStringLength,
            IntrinsicPropertyOperation::EnumName => SemanticCallRole::KotlinEnumName,
            IntrinsicPropertyOperation::CallableReferenceName => {
                SemanticCallRole::KotlinCallableReferenceName
            }
        });
    }
    if super::builtin_member_realization::string_compare_intrinsic(&declaration).is_some() {
        return Some(SemanticCallRole::KotlinStringCompareTo);
    }
    if declaration.name == "compareTo"
        && declaration.is_operator
        && !declaration.is_infix
        && declaration.ret == Ty::Int
        && crate::types::builtin_semantic(declaration.owner)
            .is_some_and(|ty| ty.is_unsigned() && declaration.params == [ty])
    {
        return Some(SemanticCallRole::KotlinUnsignedCompareTo);
    }
    if let Some(operation) =
        crate::libraries::intrinsic_const_numeric::member_operation(&declaration)
    {
        return Some(SemanticCallRole::IntrinsicConstNumeric(operation));
    }
    if super::builtin_member_realization::unsigned_to_string_type(&declaration).is_some() {
        return Some(SemanticCallRole::KotlinAnyToString);
    }
    if declaration.owner == crate::types::wk::any() {
        return match (declaration.name, declaration.params, declaration.ret) {
            ("equals", [parameter], Ty::Boolean)
                if *parameter == Ty::nullable(Ty::obj_name(crate::types::wk::any())) =>
            {
                Some(SemanticCallRole::KotlinAnyEquals)
            }
            ("hashCode", [], Ty::Int) => Some(SemanticCallRole::KotlinAnyHashCode),
            ("toString", [], Ty::String) => Some(SemanticCallRole::KotlinAnyToString),
            _ => None,
        };
    }
    let property_arity = reflect_property_owners()
        .iter()
        .find_map(|(owner, arity, _)| (declaration.owner == *owner).then_some(*arity));
    if let Some(arity) = property_arity {
        let signature_matches = declaration.params.len() == arity as usize
            && declaration
                .params
                .iter()
                .all(|parameter| parameter.is_ty_param())
            && declaration.ret.is_ty_param()
            && !declaration.is_infix;
        if signature_matches
            && ((declaration.name == "get" && !declaration.is_operator)
                || (declaration.name == "invoke" && declaration.is_operator))
        {
            return Some(SemanticCallRole::KotlinPropertyReferenceGet(arity));
        }
    }

    let mutable_property_arity = reflect_property_owners()
        .iter()
        .find_map(|(_, arity, owner)| (declaration.owner == *owner).then_some(*arity));
    if let Some(arity) = mutable_property_arity {
        let signature_matches = declaration.params.len() == arity as usize + 1
            && declaration
                .params
                .iter()
                .all(|parameter| parameter.is_ty_param())
            && declaration.ret == Ty::Unit
            && !declaration.is_operator
            && !declaration.is_infix;
        if signature_matches && declaration.name == "set" {
            return Some(SemanticCallRole::KotlinPropertyReferenceSet(arity));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semantic_roles_require_the_complete_builtin_declaration() {
        fn declaration<'a>(
            owner: TypeName,
            name: &'a str,
            params: &'a [Ty],
            ret: Ty,
        ) -> BuiltinMemberDeclaration<'a> {
            BuiltinMemberDeclaration {
                owner,
                name,
                params,
                ret,
                is_property: false,
                is_operator: false,
                is_infix: false,
                annotations: &[],
            }
        }

        let any = crate::types::wk::any();
        let nullable_any = Ty::nullable(Ty::obj_name(any));
        assert_eq!(
            semantic_call_role(declaration(any, "equals", &[nullable_any], Ty::Boolean)),
            Some(SemanticCallRole::KotlinAnyEquals)
        );
        assert_eq!(
            semantic_call_role(declaration(any, "equals", &[Ty::String], Ty::Boolean)),
            None,
            "a familiar spelling with a different declaration shape has no role"
        );
        assert_eq!(
            semantic_call_role(declaration(
                crate::types::type_name("sample/Unrelated"),
                "equals",
                &[nullable_any],
                Ty::Boolean,
            )),
            None,
            "the signature without the exact builtin owner has no role"
        );

        assert_eq!(
            semantic_call_role(declaration(
                crate::types::wk::string(),
                "compareTo",
                &[Ty::String],
                Ty::Int,
            )),
            Some(SemanticCallRole::KotlinStringCompareTo)
        );
        for (owner, parameter, result) in [
            (
                crate::types::type_name("sample/String"),
                Ty::String,
                Ty::Int,
            ),
            (crate::types::wk::string(), nullable_any, Ty::Int),
            (crate::types::wk::string(), Ty::String, Ty::Long),
        ] {
            assert_eq!(
                semantic_call_role(declaration(owner, "compareTo", &[parameter], result)),
                None,
                "a different owner or signature does not declare string comparison"
            );
        }

        for ty in [Ty::UByte, Ty::UShort, Ty::UInt, Ty::ULong] {
            let parameters = [ty];
            let mut comparison = declaration(
                ty.kotlin_class_internal().expect("an unsigned classifier"),
                "compareTo",
                &parameters,
                Ty::Int,
            );
            comparison.is_operator = true;
            assert_eq!(
                semantic_call_role(comparison),
                Some(SemanticCallRole::KotlinUnsignedCompareTo)
            );
        }
        let mut mixed = declaration(crate::types::wk::ulong(), "compareTo", &[Ty::UInt], Ty::Int);
        mixed.is_operator = true;
        assert_eq!(semantic_call_role(mixed), None);

        let parameter = Ty::ty_param("T", Ty::obj_name(any));
        let parameters = [parameter];
        let mut comparable = declaration(
            crate::types::wk::comparable(),
            "compareTo",
            &parameters,
            Ty::Int,
        );
        comparable.is_operator = true;
        assert_eq!(
            semantic_call_role(comparable),
            None,
            "Comparable's operation is known by its declaration, not by a role"
        );

        let mut callable_name = declaration(
            crate::types::type_name("kotlin/reflect/KCallable"),
            "name",
            &[],
            Ty::String,
        );
        callable_name.is_property = true;
        assert_eq!(
            semantic_call_role(callable_name),
            Some(SemanticCallRole::KotlinCallableReferenceName)
        );

        let receiver = Ty::ty_param("T", Ty::obj_name(any));
        let value = Ty::ty_param("V", Ty::obj_name(any));
        let get_parameters = [receiver];
        assert_eq!(
            semantic_call_role(declaration(
                crate::types::type_name("kotlin/reflect/KProperty1"),
                "get",
                &get_parameters,
                value,
            )),
            Some(SemanticCallRole::KotlinPropertyReferenceGet(1))
        );
        assert_eq!(
            semantic_call_role(declaration(
                crate::types::type_name("fixture/KProperty1"),
                "get",
                &get_parameters,
                value,
            )),
            None,
            "a reflection-shaped lookalike has no language role"
        );
    }

    #[test]
    fn unsigned_decimal_roles_require_the_exact_complete_declaration() {
        let declaration = |owner| BuiltinMemberDeclaration {
            owner,
            name: "toString",
            params: &[],
            ret: Ty::String,
            is_property: false,
            is_operator: false,
            is_infix: false,
            annotations: &[],
        };
        for (owner, ty) in [
            (crate::types::wk::ubyte(), Ty::UByte),
            (crate::types::wk::ushort(), Ty::UShort),
            (crate::types::wk::uint(), Ty::UInt),
            (crate::types::wk::ulong(), Ty::ULong),
        ] {
            assert_eq!(
                super::super::builtin_member_realization::unsigned_to_string_type(&declaration(
                    owner
                )),
                Some(ty),
            );
            assert_eq!(
                semantic_call_role(declaration(owner)),
                Some(SemanticCallRole::KotlinAnyToString),
            );
            for invalid in [
                BuiltinMemberDeclaration {
                    owner: crate::types::type_name("sample/UInt"),
                    ..declaration(owner)
                },
                BuiltinMemberDeclaration {
                    name: "render",
                    ..declaration(owner)
                },
                BuiltinMemberDeclaration {
                    params: &[Ty::Int],
                    ..declaration(owner)
                },
                BuiltinMemberDeclaration {
                    ret: ty,
                    ..declaration(owner)
                },
                BuiltinMemberDeclaration {
                    is_property: true,
                    ..declaration(owner)
                },
                BuiltinMemberDeclaration {
                    is_operator: true,
                    ..declaration(owner)
                },
                BuiltinMemberDeclaration {
                    is_infix: true,
                    ..declaration(owner)
                },
            ] {
                assert_eq!(semantic_call_role(invalid), None);
            }
        }
    }
}
