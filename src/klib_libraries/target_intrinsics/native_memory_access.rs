//! The serialized-IR view of `kotlinx.cinterop.nativeMemUtils`' scalar accesses.
//!
//! The metadata view (`native_memory_access` in the parent module) authenticates the same declarations for the
//! provider; this view lets a class's admission recognize a bodyless member that the target
//! realizes as a load or store, as it recognizes one bound to a runtime entry.

use crate::libraries::NativeMemoryScalar;
use crate::metadata::klib_ir::tree::{
    KlibIrArena, KlibIrFunction, KlibIrNullability, KlibIrType, KlibIrTypeId,
};
use crate::metadata::klib_ir::{KlibIrSignature, KlibIrSymbolKind};

use super::ir_string_annotation;

/// Whether `function` is exactly `nativeMemUtils.get<X>(mem: NativePointed): X` or
/// `put<X>(mem: NativePointed, value: X)` with its `@TypedIntrinsic` read or write kind.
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
    let scalar = |prefix: &str| {
        name.strip_prefix(prefix)
            .and_then(NativeMemoryScalar::of_member_suffix)
    };
    match kind {
        "INTEROP_READ_PRIMITIVE" => {
            let Some(scalar) = scalar("get") else {
                return false;
            };
            matches!(parameters.as_slice(), [mem] if is_class(arena, mem.ty, "kotlinx", "cinterop", "NativePointed"))
                && is_scalar(arena, function.return_type, scalar)
        }
        "INTEROP_WRITE_PRIMITIVE" => {
            let Some(scalar) = scalar("put") else {
                return false;
            };
            matches!(parameters.as_slice(), [mem, value]
                if is_class(arena, mem.ty, "kotlinx", "cinterop", "NativePointed")
                    && is_scalar(arena, value.ty, scalar))
                && is_class(arena, function.return_type, "kotlin", "", "Unit")
        }
        _ => false,
    }
}

fn is_scalar(arena: &KlibIrArena, id: KlibIrTypeId, scalar: NativeMemoryScalar) -> bool {
    match scalar {
        NativeMemoryScalar::Byte => is_class(arena, id, "kotlin", "", "Byte"),
        NativeMemoryScalar::Short => is_class(arena, id, "kotlin", "", "Short"),
        NativeMemoryScalar::Int => is_class(arena, id, "kotlin", "", "Int"),
        NativeMemoryScalar::Long => is_class(arena, id, "kotlin", "", "Long"),
        NativeMemoryScalar::Float => is_class(arena, id, "kotlin", "", "Float"),
        NativeMemoryScalar::Double => is_class(arena, id, "kotlin", "", "Double"),
        NativeMemoryScalar::Pointer => {
            is_class(arena, id, "kotlin", "native.internal", "NativePtr")
        }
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
