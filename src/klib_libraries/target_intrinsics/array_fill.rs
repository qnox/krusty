//! Native's `arrayFill`, authenticated by its exact `GCUnsafeCall` entry and `kotlin.collections`
//! declaration: one entry per primitive array kind, and the generic `Array<T>` entry.

use crate::libraries::{CompilerIntrinsic, ExternalCallableKind};
use crate::metadata::semantic::{KotlinFunction, KotlinType};
use crate::types::{type_name, Ty};

use super::{exact_type, semantic_type, string_annotation, KlibIntrinsicShape};

/// The element of the primitive array a `Kotlin_<Kind>Array_fillImpl` entry fills, with its
/// classifier and its array's.
pub(super) fn primitive_element(callee: &str) -> Option<(Ty, &'static str, &'static str)> {
    Some(match callee {
        "Kotlin_BooleanArray_fillImpl" => (Ty::Boolean, "kotlin/Boolean", "kotlin/BooleanArray"),
        "Kotlin_ByteArray_fillImpl" => (Ty::Byte, "kotlin/Byte", "kotlin/ByteArray"),
        "Kotlin_CharArray_fillImpl" => (Ty::Char, "kotlin/Char", "kotlin/CharArray"),
        "Kotlin_ShortArray_fillImpl" => (Ty::Short, "kotlin/Short", "kotlin/ShortArray"),
        "Kotlin_IntArray_fillImpl" => (Ty::Int, "kotlin/Int", "kotlin/IntArray"),
        "Kotlin_LongArray_fillImpl" => (Ty::Long, "kotlin/Long", "kotlin/LongArray"),
        "Kotlin_FloatArray_fillImpl" => (Ty::Float, "kotlin/Float", "kotlin/FloatArray"),
        "Kotlin_DoubleArray_fillImpl" => (Ty::Double, "kotlin/Double", "kotlin/DoubleArray"),
        _ => return None,
    })
}

/// The `Kotlin_<Kind>Array_fillImpl` entry `callee` as the fill of its primitive array.
pub(super) fn primitive(
    placement: crate::libraries::CallablePlacement,
    declaration: &KotlinFunction,
    callee: &str,
) -> Option<KlibIntrinsicShape> {
    let (element, element_class, array_class) = primitive_element(callee)?;
    fill(
        placement,
        declaration,
        element,
        element_class,
        KotlinType::class(array_class),
    )
}

/// Native's `arrayFill` of a specialized primitive array: `(array, fromIndex, toIndex, value)`.
fn fill(
    placement: crate::libraries::CallablePlacement,
    declaration: &KotlinFunction,
    element: Ty,
    element_class: &str,
    declared: KotlinType,
) -> Option<KlibIntrinsicShape> {
    let array = Ty::array(element);
    if declared.internal().map(type_name) != array.obj_internal() {
        return None;
    }
    let [target, from, to, value] = declaration.params.as_slice() else {
        return None;
    };
    (placement == crate::libraries::CallablePlacement::Package(type_name("kotlin/collections"))
        && declaration.receiver.is_none()
        && declaration.formals.is_empty()
        && *target == declared
        && [from, to]
            .into_iter()
            .all(|index| semantic_type(index) == Some(Ty::Int))
        && exact_type(value, element_class)
        && exact_type(&declaration.ret, "kotlin/Unit"))
    .then(|| KlibIntrinsicShape {
        operation: CompilerIntrinsic::ArrayFill { array },
        kind: ExternalCallableKind::TopLevel,
        receiver: None,
        params: vec![array, Ty::Int, Ty::Int, element],
        ret: Ty::Unit,
    })
}

/// Native's external intrinsics that declare a type parameter: `arrayFill` of `Array<T>`.
pub(super) fn generic(
    placement: crate::libraries::CallablePlacement,
    declaration: &KotlinFunction,
) -> Option<KlibIntrinsicShape> {
    if !declaration.is_external {
        return None;
    }
    match string_annotation(
        &declaration.annotation_applications,
        type_name("kotlin/native/internal/GCUnsafeCall"),
        "callee",
    )? {
        "Kotlin_Array_fillImpl" => of_type_parameter(placement, declaration),
        _ => None,
    }
}

/// Native's `arrayFill` of `Array<T>`: `fun <T> arrayFill(array: Array<T>, fromIndex, toIndex,
/// value: T)`, whose one type parameter is exactly the array's element and the value's type.
fn of_type_parameter(
    placement: crate::libraries::CallablePlacement,
    declaration: &KotlinFunction,
) -> Option<KlibIntrinsicShape> {
    let [parameter] = declaration.formals.as_slice() else {
        return None;
    };
    let [target, from, to, value] = declaration.params.as_slice() else {
        return None;
    };
    let is_parameter = |ty: &KotlinType| matches!(ty, KotlinType::Param { id, nullable: false, .. } if *id == parameter.id);
    let element = Ty::nullable(Ty::obj_name(crate::types::wk::any()));
    let array = Ty::array(element);
    (placement == crate::libraries::CallablePlacement::Package(type_name("kotlin/collections"))
        && declaration.receiver.is_none()
        && matches!(
            target,
            KotlinType::Class { internal, args, nullable: false, .. }
                if type_name(internal) == array.obj_internal().expect("an array is a class")
                    && matches!(args.as_slice(), [argument] if is_parameter(argument))
        )
        && [from, to]
            .into_iter()
            .all(|index| semantic_type(index) == Some(Ty::Int))
        && is_parameter(value)
        && exact_type(&declaration.ret, "kotlin/Unit"))
    .then(|| KlibIntrinsicShape {
        operation: CompilerIntrinsic::ArrayFill { array },
        kind: ExternalCallableKind::TopLevel,
        receiver: None,
        params: vec![array, Ty::Int, Ty::Int, element],
        ret: Ty::Unit,
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::declaration;
    use super::super::{authenticate, TargetIntrinsicPlatform};
    use super::*;
    use crate::metadata::semantic::{AnnotationApplication, AnnotationArgument};

    #[test]
    fn native_gc_unsafe_array_fill_requires_the_exact_entry_package_and_element() {
        let gc_unsafe = |callee: &str| AnnotationApplication {
            identity: type_name("kotlin/native/internal/GCUnsafeCall"),
            arguments: vec![(
                "callee".to_owned(),
                AnnotationArgument::String(callee.to_owned()),
            )],
        };
        let native = Some(TargetIntrinsicPlatform::Native);
        let collections =
            crate::libraries::CallablePlacement::Package(type_name("kotlin/collections"));
        let fill = |array: &str, value: &str, entry: &str| {
            let mut declaration = declaration(
                "arrayFill",
                &[array, "kotlin/Int", "kotlin/Int", value],
                "kotlin/Unit",
                gc_unsafe(entry),
            );
            declaration.params[0] = KotlinType::class(array);
            declaration
        };
        for (entry, array, element, value) in [
            (
                "Kotlin_ByteArray_fillImpl",
                "kotlin/ByteArray",
                Ty::Byte,
                "kotlin/Byte",
            ),
            (
                "Kotlin_CharArray_fillImpl",
                "kotlin/CharArray",
                Ty::Char,
                "kotlin/Char",
            ),
            (
                "Kotlin_BooleanArray_fillImpl",
                "kotlin/BooleanArray",
                Ty::Boolean,
                "kotlin/Boolean",
            ),
        ] {
            let carried = Ty::array(element);
            assert_eq!(
                authenticate(native, collections, &fill(array, value, entry)),
                Some(KlibIntrinsicShape {
                    operation: CompilerIntrinsic::ArrayFill { array: carried },
                    kind: ExternalCallableKind::TopLevel,
                    receiver: None,
                    params: vec![carried, Ty::Int, Ty::Int, element],
                    ret: Ty::Unit,
                }),
                "{entry}"
            );
            assert!(
                authenticate(None, collections, &fill(array, value, entry)).is_none(),
                "{entry}"
            );
            assert!(
                authenticate(
                    native,
                    crate::libraries::CallablePlacement::Package(type_name("kotlin")),
                    &fill(array, value, entry)
                )
                .is_none(),
                "{entry}"
            );
            // The value is the element's own type, and the entry names one array kind.
            assert!(
                authenticate(native, collections, &fill(array, "kotlin/Long", entry)).is_none(),
                "{entry}"
            );
            assert!(authenticate(
                native,
                collections,
                &fill(array, value, "Kotlin_LongArray_fillImpl")
            )
            .is_none());
        }
        assert!(authenticate(
            native,
            collections,
            &fill("kotlin/IntArray", "kotlin/Int", "User_IntArray_fillImpl")
        )
        .is_none());
    }
}
