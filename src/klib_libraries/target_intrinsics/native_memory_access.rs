//! The serialized-IR view of `kotlinx.cinterop.nativeMemUtils`' scalar accesses.
//!
//! `DependencyCallableSignature::native_memory_access` recognizes the same declarations by the same
//! shape rule over the provider's types; this view lets a class's admission recognize a bodyless member that the target
//! realizes as a load or store, as it recognizes one bound to a runtime entry.

use crate::libraries::{NativeMemoryAccess, NativeMemoryScalar, NativeMemoryType};
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrFunction, KlibIrNullability, KlibIrType, KlibIrTypeId,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbolKind};

use super::ir_string_annotation;

/// Whether `function` is a `nativeMemUtils` member shaped `(NativePointed): X` or
/// `(NativePointed, X): Unit` for one scalar `X`, with its `@TypedIntrinsic` read or write kind.
pub(crate) fn is_native_memory_access_ir(arena: &KlibIrArena, function: &KlibIrFunction) -> bool {
    use crate::metadata::function_flags::{IS_EXTERNAL, IS_INLINE, IS_SUSPEND};
    let KlibIrSignature::Public(signature) = &function.base.symbol.signature else {
        return false;
    };
    let [class, name] = signature.declaration().segments() else {
        return false;
    };
    if function.body.is_some()
        || function.constructor
        || function.base.flags & (IS_EXTERNAL | IS_INLINE | IS_SUSPEND) != IS_EXTERNAL
        || !function.type_parameters.is_empty()
        || function.extension_receiver.is_some()
        || !function.context_parameters.is_empty()
        || signature.package().segments() != ["kotlinx", "cinterop"]
        || class != "nativeMemUtils"
    {
        return false;
    }
    let Some(kind) = ir_string_annotation(
        arena,
        &function.base.annotations,
        &["kotlin", "native", "internal"],
        &["TypedIntrinsic", "<init>"],
    ) else {
        return false;
    };
    let parameters = &function.regular_parameters;
    // The 128-bit vector access is the same member family. No target here realizes it, so a call
    // of it stays a frontend-visible decline, but it does not take the object's other, realized
    // accesses with it.
    match (kind, name.as_str()) {
        ("INTEROP_READ_PRIMITIVE", "getVector") => {
            return matches!(function.regular_parameters.as_slice(), [mem]
                if is_class(arena, mem.ty, "kotlinx", "cinterop", "NativePointed"))
                && is_class(
                    arena,
                    function.return_type,
                    "kotlinx",
                    "cinterop",
                    "Vector128",
                );
        }
        ("INTEROP_WRITE_PRIMITIVE", "putVector") => {
            return matches!(function.regular_parameters.as_slice(), [mem, value]
                if is_class(arena, mem.ty, "kotlinx", "cinterop", "NativePointed")
                    && is_class(arena, value.ty, "kotlinx", "cinterop", "Vector128"))
                && is_class(arena, function.return_type, "kotlin", "", "Unit");
        }
        _ => {}
    }
    let shape = |id| ir_type_shape(arena, id);
    let parameters: Vec<_> = parameters
        .iter()
        .map(|parameter| shape(parameter.ty))
        .collect();
    // The `TypedIntrinsic` kind agrees with the direction the declared shape has.
    matches!(
        (
            NativeMemoryAccess::of_shape(&parameters, shape(function.return_type)),
            kind
        ),
        (Some(NativeMemoryAccess::Read(_)), "INTEROP_READ_PRIMITIVE")
            | (
                Some(NativeMemoryAccess::Write(_)),
                "INTEROP_WRITE_PRIMITIVE"
            )
    )
}

/// The recognizer's view of one serialized type.
fn ir_type_shape(arena: &KlibIrArena, id: KlibIrTypeId) -> NativeMemoryType {
    use NativeMemoryScalar::{Byte, Double, Float, Int, Long, Pointer, Short};
    let class = |first, rest, name| is_class(arena, id, first, rest, name);
    if class("kotlinx", "cinterop", "NativePointed") {
        NativeMemoryType::Pointed
    } else if class("kotlin", "", "Unit") {
        NativeMemoryType::Unit
    } else if class("kotlin", "", "Byte") {
        NativeMemoryType::Scalar(Byte)
    } else if class("kotlin", "", "Short") {
        NativeMemoryType::Scalar(Short)
    } else if class("kotlin", "", "Int") {
        NativeMemoryType::Scalar(Int)
    } else if class("kotlin", "", "Long") {
        NativeMemoryType::Scalar(Long)
    } else if class("kotlin", "", "Float") {
        NativeMemoryType::Scalar(Float)
    } else if class("kotlin", "", "Double") {
        NativeMemoryType::Scalar(Double)
    } else if class("kotlin", "native.internal", "NativePtr") {
        NativeMemoryType::Scalar(Pointer)
    } else {
        NativeMemoryType::Other
    }
}

/// Whether `id` is exactly the non-null, argument-free class `package`/`declaration`, the package
/// spelled as dot-separated segments (`""` for none beyond the first).
fn is_class(
    arena: &KlibIrArena,
    id: KlibIrTypeId,
    first: &str,
    rest: &str,
    declaration: &str,
) -> bool {
    let KlibIrType::Simple {
        classifier,
        nullability: KlibIrNullability::NotSpecified | KlibIrNullability::DefinitelyNotNull,
        arguments,
        annotations,
        abbreviation: None,
    } = arena.ty(id)
    else {
        return false;
    };
    let KlibIrSignature::Public(signature) = &classifier.signature else {
        return false;
    };
    let package =
        std::iter::once(first).chain(rest.split('.').filter(|segment| !segment.is_empty()));
    classifier.kind == KlibIrSymbolKind::Class
        && arguments.is_empty()
        && annotations.is_empty()
        && signature.member_id().is_none()
        && signature
            .package()
            .segments()
            .iter()
            .map(String::as_str)
            .eq(package)
        && signature.declaration().segments() == [declaration]
}
