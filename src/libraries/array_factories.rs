//! Exact semantic identities for compiler-provided Kotlin array factories.
//!
//! These declarations have no ordinary callable implementation. Symbol providers attach the
//! resulting kind while normalizing the selected `kotlin` package declaration; checked FIR and
//! common lowering then consume that identity without consulting the legacy synthetic-IR registry.

use crate::metadata::id_signature::{
    callable_signature, CallableShape, DeclarationContainer, KlibPublicIdSignature, Placement,
    TypeParameterShape,
};
use crate::metadata::semantic::KotlinType;
use crate::types::{ArrayFactoryKind, Ty};

pub(crate) fn kotlin_array_factory_kind(name: &str) -> Option<ArrayFactoryKind> {
    Some(match name {
        "intArrayOf" => ArrayFactoryKind::PrimitiveVararg(Ty::Int),
        "longArrayOf" => ArrayFactoryKind::PrimitiveVararg(Ty::Long),
        "doubleArrayOf" => ArrayFactoryKind::PrimitiveVararg(Ty::Double),
        "floatArrayOf" => ArrayFactoryKind::PrimitiveVararg(Ty::Float),
        "booleanArrayOf" => ArrayFactoryKind::PrimitiveVararg(Ty::Boolean),
        "charArrayOf" => ArrayFactoryKind::PrimitiveVararg(Ty::Char),
        "byteArrayOf" => ArrayFactoryKind::PrimitiveVararg(Ty::Byte),
        "shortArrayOf" => ArrayFactoryKind::PrimitiveVararg(Ty::Short),
        "ubyteArrayOf" => ArrayFactoryKind::PrimitiveVararg(Ty::UByte),
        "ushortArrayOf" => ArrayFactoryKind::PrimitiveVararg(Ty::UShort),
        "uintArrayOf" => ArrayFactoryKind::PrimitiveVararg(Ty::UInt),
        "ulongArrayOf" => ArrayFactoryKind::PrimitiveVararg(Ty::ULong),
        "IntArray" => ArrayFactoryKind::PrimitiveSize(Ty::Int),
        "LongArray" => ArrayFactoryKind::PrimitiveSize(Ty::Long),
        "DoubleArray" => ArrayFactoryKind::PrimitiveSize(Ty::Double),
        "FloatArray" => ArrayFactoryKind::PrimitiveSize(Ty::Float),
        "BooleanArray" => ArrayFactoryKind::PrimitiveSize(Ty::Boolean),
        "CharArray" => ArrayFactoryKind::PrimitiveSize(Ty::Char),
        "ByteArray" => ArrayFactoryKind::PrimitiveSize(Ty::Byte),
        "ShortArray" => ArrayFactoryKind::PrimitiveSize(Ty::Short),
        "arrayOf" => ArrayFactoryKind::ReferenceVararg,
        "Array" => ArrayFactoryKind::ReferenceSize,
        "emptyArray" => ArrayFactoryKind::EmptyReference,
        "arrayOfNulls" => ArrayFactoryKind::NullableReference,
        _ => return None,
    })
}

/// The symbol a serialized primitive-array literal names when it materializes its vararg.
pub(crate) fn primitive_klib_array_factory_signature(array: Ty) -> Option<KlibPublicIdSignature> {
    let class = array.obj_internal()?;
    if array.is_reference_array() || !class.package_matches("kotlin") || array.is_unsigned_array() {
        return None;
    }
    let simple = class.segment_ref();
    let mut name = simple[..1].to_ascii_lowercase();
    name.push_str(&simple[1..]);
    name.push_str("Of");
    klib_array_factory_signature(&name, &KotlinType::class(class.render()), Vec::new())
}

pub(crate) fn klib_array_factory_signature<'a>(
    name: &str,
    vararg: &'a KotlinType,
    type_parameters: Vec<TypeParameterShape<'a, KotlinType>>,
) -> Option<KlibPublicIdSignature> {
    let package = ["kotlin".to_owned()];
    callable_signature(
        DeclarationContainer::<KotlinType> {
            package: &package,
            classes: &[],
            native_interop_library: false,
        },
        &CallableShape {
            name,
            contexts: Vec::new(),
            receiver: None,
            params: vec![vararg],
            vararg: Some(0),
            type_parameters,
            expect: false,
            placement: Placement::Ordinary,
        },
    )
    .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_only_declared_kotlin_array_factories() {
        assert_eq!(
            kotlin_array_factory_kind("uintArrayOf"),
            Some(ArrayFactoryKind::PrimitiveVararg(Ty::UInt))
        );
        assert_eq!(
            kotlin_array_factory_kind("Array"),
            Some(ArrayFactoryKind::ReferenceSize)
        );
        assert_eq!(kotlin_array_factory_kind("arrayOfAnything"), None);
    }
}
