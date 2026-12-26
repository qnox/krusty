//! Provider-boundary classification of the stdlib numeric declarations kotlinc evaluates at
//! compile time.
//!
//! kotlinc's `ConstEvaluationLowering` folds a call to any declaration marked
//! `@IntrinsicConstEvaluation` once its operands are constants. Most of those declarations are
//! already compiler intrinsics or carry an override role (`toString`, `equals`, `compareTo`). The
//! unsigned value classes' operations and conversions, the signed-to-unsigned conversions, and
//! `floorDiv`/`mod` are ordinary stdlib declarations, so this module names their operation from
//! the complete declaration: the annotation, the qualified owner or package, the receiver, every
//! parameter, and the result. A same-named declaration with any other shape stays unclassified.

use crate::libraries::builtin_declaration::{BuiltinFunctionDeclaration, BuiltinMemberDeclaration};
use crate::libraries::FnKind;
use crate::types::{ConstNumericOperation, ConstUnaryNumeric, Ty, TypeName};

/// The step or conversion a selected numeric builtin member is, from its exact signature.
pub(crate) fn unary_member(
    declaration: &BuiltinMemberDeclaration<'_>,
) -> Option<ConstUnaryNumeric> {
    if declaration.is_property || declaration.is_infix || !declaration.params.is_empty() {
        return None;
    }
    if declaration.is_operator
        && crate::types::builtin_semantic(declaration.owner) == Some(declaration.ret)
        && (is_numeric(declaration.ret) || declaration.ret == Ty::Char)
    {
        // The 2.5 evaluator recognizes these exact declarations from its builtin table.
        match declaration.name {
            "inc" => return Some(ConstUnaryNumeric::Increment),
            "dec" => return Some(ConstUnaryNumeric::Decrement),
            _ => {}
        }
    }
    (is_intrinsic_const(declaration.annotations)
        && unsigned_owner(declaration.owner).is_some()
        && conversion_target(declaration.name) == Some(declaration.ret)
        && is_numeric(declaration.ret))
    .then_some(ConstUnaryNumeric::Conversion)
}

/// The conversion an annotated `kotlin` package extension is: a signed value to an unsigned type.
pub(crate) fn unary_function(
    declaration: &BuiltinFunctionDeclaration<'_>,
    annotations: &[TypeName],
) -> Option<ConstUnaryNumeric> {
    (function_shape(declaration, annotations)
        && declaration.params.is_empty()
        && declaration.receiver.is_some_and(is_signed)
        && conversion_target(declaration.name) == Some(declaration.ret)
        && is_unsigned(declaration.ret))
    .then_some(ConstUnaryNumeric::Conversion)
}

/// The step or conversion the selected member is, read from its complete declaration.
pub(crate) fn selected_member_unary(
    member: &crate::libraries::LibraryMember,
) -> Option<ConstUnaryNumeric> {
    let crate::types::SemanticCallableOwner::Classifier(owner) = member.declaration_owner? else {
        return None;
    };
    unary_member(&BuiltinMemberDeclaration {
        owner,
        name: &member.name,
        params: &member.params,
        ret: member.ret,
        is_property: false,
        is_operator: member.is_operator(),
        is_infix: member.is_infix(),
        annotations: &member.annotations,
    })
}

/// The builtin scalar operation the selected member is, read from its complete declaration: the
/// one match the provider's realization also uses.
pub(crate) fn selected_member_scalar(
    member: &crate::libraries::LibraryMember,
) -> Option<super::builtin_member_realization::ScalarMemberOperation> {
    let crate::types::SemanticCallableOwner::Classifier(owner) = member.declaration_owner? else {
        return None;
    };
    super::builtin_member_realization::scalar_member_operation(&BuiltinMemberDeclaration {
        owner,
        name: &member.name,
        params: &member.params,
        ret: member.ret,
        is_property: false,
        is_operator: member.is_operator(),
        is_infix: member.is_infix(),
        annotations: &member.annotations,
    })
}

/// The conversion the selected package extension is, read from its complete declaration. The
/// receiver is the first parameter of an extension callable.
pub(crate) fn selected_callable_unary(
    callable: &crate::libraries::LibraryCallable,
) -> Option<ConstUnaryNumeric> {
    let crate::types::SemanticCallableOwner::Package(package) = callable.declaration_owner? else {
        return None;
    };
    let (receiver, params) = callable.params.split_first()?;
    unary_function(
        &BuiltinFunctionDeclaration {
            package,
            name: &callable.name,
            kind: FnKind::Extension,
            receiver: Some(*receiver),
            params,
            ret: callable.ret,
            context_count: callable.context_count,
            type_parameter_count: callable
                .generic_sig
                .as_ref()
                .map_or(0, |signature| signature.formals.len()),
            vararg: callable.vararg_index,
            is_suspend: callable.suspend,
            is_operator: false,
            is_infix: false,
        },
        &callable.annotations,
    )
}

/// The operation of a checked numeric builtin eligible for constant evaluation.
pub(crate) fn member_operation(
    declaration: &BuiltinMemberDeclaration<'_>,
) -> Option<ConstNumericOperation> {
    if declaration.is_property {
        return None;
    }
    if !is_intrinsic_const(declaration.annotations) {
        return None;
    }
    let owner = unsigned_owner(declaration.owner)?;
    if matches!(owner, Ty::UByte | Ty::UShort) && !declaration.is_operator {
        if let Some(bitwise) = subword_bitwise_operation(
            declaration.name,
            declaration.is_infix,
            declaration.params,
            owner,
            declaration.ret,
        ) {
            return Some(bitwise);
        }
    }
    if declaration.is_infix {
        return None;
    }
    match (declaration.name, declaration.params) {
        ("compareTo", [other]) => (declaration.is_operator
            && is_unsigned(*other)
            && *other != owner
            && declaration.ret == Ty::Int)
            .then_some(ConstNumericOperation::CompareTo),
        (name, [other]) => {
            let operation = binary_operation(name, declaration.is_operator)?;
            (is_unsigned(*other) && is_unsigned(declaration.ret)).then_some(operation)
        }
        _ => None,
    }
}

/// The operation of a `kotlin.experimental` sub-word bitwise extension (`Byte`/`Short`), or an
/// annotated `kotlin` package extension (`floorDiv`/`mod` on signed values).
pub(crate) fn function_operation(
    declaration: &BuiltinFunctionDeclaration<'_>,
    annotations: &[TypeName],
) -> Option<ConstNumericOperation> {
    if let Some(bitwise) = experimental_bitwise_operation(declaration) {
        return Some(bitwise);
    }
    if !function_shape(declaration, annotations) {
        return None;
    }
    let receiver = declaration.receiver?;
    if !is_signed(receiver) {
        return None;
    }
    match (declaration.name, declaration.params) {
        ("floorDiv", [other]) => {
            (is_integral(receiver) && is_integral(*other) && is_integral(declaration.ret))
                .then_some(ConstNumericOperation::FloorDivide)
        }
        ("mod", [other]) => {
            ((is_integral(receiver) && is_integral(*other) && is_integral(declaration.ret))
                || (is_floating(receiver) && is_floating(*other) && is_floating(declaration.ret)))
            .then_some(ConstNumericOperation::Modulo)
        }
        _ => None,
    }
}

fn experimental_bitwise_operation(
    declaration: &BuiltinFunctionDeclaration<'_>,
) -> Option<ConstNumericOperation> {
    if !declaration.package.matches("kotlin/experimental")
        || declaration.kind != FnKind::Extension
        || declaration.context_count != 0
        || declaration.type_parameter_count != 0
        || declaration.vararg.is_some()
        || declaration.is_suspend
        || declaration.is_operator
    {
        return None;
    }
    let receiver = declaration
        .receiver
        .filter(|&ty| matches!(ty, Ty::Byte | Ty::Short))?;
    subword_bitwise_operation(
        declaration.name,
        declaration.is_infix,
        declaration.params,
        receiver,
        declaration.ret,
    )
}

fn subword_bitwise_operation(
    name: &str,
    is_infix: bool,
    params: &[Ty],
    element: Ty,
    ret: Ty,
) -> Option<ConstNumericOperation> {
    if ret != element {
        return None;
    }
    if is_infix {
        if params != [element] {
            return None;
        }
        match name {
            "and" => Some(ConstNumericOperation::BitwiseAnd),
            "or" => Some(ConstNumericOperation::BitwiseOr),
            "xor" => Some(ConstNumericOperation::BitwiseXor),
            _ => None,
        }
    } else {
        (params.is_empty() && name == "inv").then_some(ConstNumericOperation::BitwiseNot)
    }
}

/// An annotated plain `kotlin` package extension: no context, type parameter, vararg, or modifier.
fn function_shape(declaration: &BuiltinFunctionDeclaration<'_>, annotations: &[TypeName]) -> bool {
    declaration.package == crate::types::wk::kotlin_package()
        && declaration.kind == FnKind::Extension
        && declaration.context_count == 0
        && declaration.type_parameter_count == 0
        && declaration.vararg.is_none()
        && !declaration.is_suspend
        && !declaration.is_operator
        && !declaration.is_infix
        && is_intrinsic_const(annotations)
}

/// Whether the selected declaration allows intrinsic constant evaluation.
pub(crate) fn is_intrinsic_const(annotations: &[TypeName]) -> bool {
    annotations.contains(&crate::types::wk::intrinsic_const_evaluation())
}

fn binary_operation(name: &str, is_operator: bool) -> Option<ConstNumericOperation> {
    Some(match (name, is_operator) {
        ("plus", true) => ConstNumericOperation::Add,
        ("minus", true) => ConstNumericOperation::Subtract,
        ("times", true) => ConstNumericOperation::Multiply,
        ("div", true) => ConstNumericOperation::Divide,
        ("rem", true) => ConstNumericOperation::Remainder,
        ("floorDiv", false) => ConstNumericOperation::FloorDivide,
        ("mod", false) => ConstNumericOperation::Modulo,
        _ => return None,
    })
}

/// The type a `toX()` conversion's name promises; the declaration's result must agree with it.
fn conversion_target(name: &str) -> Option<Ty> {
    Some(match name {
        "toByte" => Ty::Byte,
        "toShort" => Ty::Short,
        "toInt" => Ty::Int,
        "toLong" => Ty::Long,
        "toFloat" => Ty::Float,
        "toDouble" => Ty::Double,
        "toUByte" => Ty::UByte,
        "toUShort" => Ty::UShort,
        "toUInt" => Ty::UInt,
        "toULong" => Ty::ULong,
        _ => return None,
    })
}

fn unsigned_owner(owner: TypeName) -> Option<Ty> {
    use crate::types::wk;
    [
        (wk::ubyte(), Ty::UByte),
        (wk::ushort(), Ty::UShort),
        (wk::uint(), Ty::UInt),
        (wk::ulong(), Ty::ULong),
    ]
    .into_iter()
    .find_map(|(name, ty)| (name == owner).then_some(ty))
}

fn is_unsigned(ty: Ty) -> bool {
    matches!(ty, Ty::UByte | Ty::UShort | Ty::UInt | Ty::ULong)
}

fn is_integral(ty: Ty) -> bool {
    matches!(ty, Ty::Byte | Ty::Short | Ty::Int | Ty::Long)
}

fn is_floating(ty: Ty) -> bool {
    matches!(ty, Ty::Float | Ty::Double)
}

fn is_signed(ty: Ty) -> bool {
    is_integral(ty) || is_floating(ty)
}

fn is_numeric(ty: Ty) -> bool {
    is_signed(ty) || is_unsigned(ty)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member<'a>(
        name: &'a str,
        params: &'a [Ty],
        ret: Ty,
        annotations: &'a [TypeName],
    ) -> BuiltinMemberDeclaration<'a> {
        BuiltinMemberDeclaration {
            owner: crate::types::wk::uint(),
            name,
            params,
            ret,
            is_property: false,
            is_operator: !name.starts_with("to"),
            is_infix: false,
            annotations,
        }
    }

    #[test]
    fn an_unsigned_member_needs_the_annotation_and_its_complete_shape() {
        let annotated = [crate::types::wk::intrinsic_const_evaluation()];
        assert_eq!(
            member_operation(&member("plus", &[Ty::UInt], Ty::UInt, &annotated)),
            Some(ConstNumericOperation::Add)
        );
        assert_eq!(
            member_operation(&member("plus", &[Ty::UInt], Ty::UInt, &[])),
            None
        );
        assert_eq!(
            member_operation(&member("plus", &[Ty::Int], Ty::UInt, &annotated)),
            None
        );
        assert_eq!(
            member_operation(&member("toLong", &[], Ty::Long, &annotated)),
            None
        );
        assert_eq!(
            unary_member(&member("toLong", &[], Ty::Long, &annotated)),
            Some(ConstUnaryNumeric::Conversion)
        );
        assert_eq!(
            unary_member(&member("toLong", &[], Ty::Int, &annotated)),
            None
        );
        // `UInt.compareTo(UInt)` is the `Comparable` override, named by its own role.
        assert_eq!(
            member_operation(&member("compareTo", &[Ty::UInt], Ty::Int, &annotated)),
            None
        );
        assert_eq!(
            member_operation(&member("compareTo", &[Ty::UByte], Ty::Int, &annotated)),
            Some(ConstNumericOperation::CompareTo)
        );
    }

    #[test]
    fn subword_bitwise_members_and_experimental_extensions_classify_by_complete_shape() {
        let annotated = [crate::types::wk::intrinsic_const_evaluation()];
        let ubyte_member = |name, is_infix, params, ret, annotations| BuiltinMemberDeclaration {
            owner: crate::types::wk::ubyte(),
            name,
            params,
            ret,
            is_property: false,
            is_operator: false,
            is_infix,
            annotations,
        };
        assert_eq!(
            member_operation(&ubyte_member(
                "and",
                true,
                &[Ty::UByte],
                Ty::UByte,
                &annotated
            )),
            Some(ConstNumericOperation::BitwiseAnd)
        );
        assert_eq!(
            member_operation(&ubyte_member("inv", false, &[], Ty::UByte, &annotated)),
            Some(ConstNumericOperation::BitwiseNot)
        );
        // Unannotated or non-infix binary `UByte` bitwise calls stay unclassified.
        assert_eq!(
            member_operation(&ubyte_member("or", true, &[Ty::UByte], Ty::UByte, &[])),
            None
        );
        assert_eq!(
            member_operation(&ubyte_member(
                "xor",
                false,
                &[Ty::UByte],
                Ty::UByte,
                &annotated
            )),
            None
        );
        // `UInt` bitwise operations keep their `CompilerIntrinsic::PrimitiveBit*`.
        let uint_and = BuiltinMemberDeclaration {
            owner: crate::types::wk::uint(),
            name: "and",
            params: &[Ty::UInt],
            ret: Ty::UInt,
            is_property: false,
            is_operator: false,
            is_infix: true,
            annotations: &annotated,
        };
        assert_eq!(member_operation(&uint_and), None);

        let exp = |package, name, is_infix, receiver, params, ret| BuiltinFunctionDeclaration {
            package: crate::types::type_name(package),
            name,
            kind: FnKind::Extension,
            receiver: Some(receiver),
            params,
            ret,
            context_count: 0,
            type_parameter_count: 0,
            vararg: None,
            is_suspend: false,
            is_operator: false,
            is_infix,
        };
        assert_eq!(
            function_operation(
                &exp(
                    "kotlin/experimental",
                    "and",
                    true,
                    Ty::Byte,
                    &[Ty::Byte],
                    Ty::Byte
                ),
                &[]
            ),
            Some(ConstNumericOperation::BitwiseAnd)
        );
        assert_eq!(
            function_operation(
                &exp(
                    "kotlin/experimental",
                    "or",
                    true,
                    Ty::Short,
                    &[Ty::Short],
                    Ty::Short
                ),
                &[]
            ),
            Some(ConstNumericOperation::BitwiseOr)
        );
        assert_eq!(
            function_operation(
                &exp(
                    "kotlin/experimental",
                    "xor",
                    true,
                    Ty::Byte,
                    &[Ty::Byte],
                    Ty::Byte
                ),
                &[]
            ),
            Some(ConstNumericOperation::BitwiseXor)
        );
        assert_eq!(
            function_operation(
                &exp(
                    "kotlin/experimental",
                    "inv",
                    false,
                    Ty::Short,
                    &[],
                    Ty::Short
                ),
                &[]
            ),
            Some(ConstNumericOperation::BitwiseNot)
        );
        assert_eq!(
            function_operation(
                &exp("kotlin", "and", true, Ty::Byte, &[Ty::Byte], Ty::Byte),
                &[]
            ),
            None
        );
        assert_eq!(
            function_operation(
                &exp(
                    "kotlin/experimental",
                    "and",
                    true,
                    Ty::Int,
                    &[Ty::Int],
                    Ty::Int
                ),
                &[]
            ),
            None
        );
        assert_eq!(
            function_operation(
                &exp(
                    "kotlin/experimental",
                    "and",
                    false,
                    Ty::Byte,
                    &[Ty::Byte],
                    Ty::Byte
                ),
                &[]
            ),
            None
        );
        assert_eq!(
            function_operation(
                &exp(
                    "kotlin/experimental",
                    "and",
                    true,
                    Ty::Byte,
                    &[Ty::Byte],
                    Ty::Int
                ),
                &[]
            ),
            None
        );
    }
}
