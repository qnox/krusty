//! Native's `kotlin.internal.dtoa` element accessors that skip the bounds check, authenticated by
//! their exact `@GCUnsafeCall` entry, package and operand types.

use crate::libraries::{CompilerIntrinsic, ExternalCallableKind};
use crate::metadata::semantic::{KotlinFunction, KotlinType};
use crate::types::{type_name, Ty};

use super::{exact_type, KlibIntrinsicShape};

/// The runtime entries, with the element kind each addresses and whether it stores.
const ENTRIES: [(&str, Ty, &str, bool); 6] = [
    (
        "Kotlin_IntArray_get_without_BoundCheck",
        Ty::Int,
        "kotlin/IntArray",
        false,
    ),
    (
        "Kotlin_IntArray_set_without_BoundCheck",
        Ty::Int,
        "kotlin/IntArray",
        true,
    ),
    (
        "Kotlin_LongArray_get_without_BoundCheck",
        Ty::Long,
        "kotlin/LongArray",
        false,
    ),
    (
        "Kotlin_LongArray_set_without_BoundCheck",
        Ty::Long,
        "kotlin/LongArray",
        true,
    ),
    (
        "Kotlin_DoubleArray_get_without_BoundCheck",
        Ty::Double,
        "kotlin/DoubleArray",
        false,
    ),
    (
        "Kotlin_DoubleArray_set_without_BoundCheck",
        Ty::Double,
        "kotlin/DoubleArray",
        true,
    ),
];

pub(super) fn is_entry(entry: &str) -> bool {
    ENTRIES.iter().any(|(name, ..)| *name == entry)
}

/// A top-level external over one specialized primitive array and an `Int` index, reading the
/// element or storing one; the entry names the one array kind it addresses.
pub(super) fn authenticate(
    entry: &str,
    placement: crate::libraries::CallablePlacement,
    declaration: &KotlinFunction,
) -> Option<KlibIntrinsicShape> {
    let (_, element, array_class, store) =
        ENTRIES.iter().find(|(name, ..)| *name == entry).copied()?;
    shape(
        placement,
        declaration,
        element,
        KotlinType::class(array_class),
        store,
    )
}

fn shape(
    placement: crate::libraries::CallablePlacement,
    declaration: &KotlinFunction,
    element: Ty,
    declared: KotlinType,
    store: bool,
) -> Option<KlibIntrinsicShape> {
    let array = Ty::array(element);
    if declared.internal().map(type_name) != array.obj_internal() {
        return None;
    }
    let element_class = match element {
        Ty::Int => "kotlin/Int",
        Ty::Long => "kotlin/Long",
        Ty::Double => "kotlin/Double",
        _ => return None,
    };
    let (params, ret, expected) = if store {
        (
            vec![array, Ty::Int, element],
            Ty::Unit,
            ["", "kotlin/Int", element_class],
        )
    } else {
        (vec![array, Ty::Int], element, ["", "kotlin/Int", ""])
    };
    let operands_match = declaration.params.len() == params.len()
        && declaration.params[0] == declared
        && declaration.params[1..]
            .iter()
            .zip(&expected[1..])
            .all(|(parameter, class)| exact_type(parameter, class));
    let result_class = if store { "kotlin/Unit" } else { element_class };
    (placement == crate::libraries::CallablePlacement::Package(type_name("kotlin/internal/dtoa"))
        && declaration.receiver.is_none()
        && operands_match
        && exact_type(&declaration.ret, result_class))
    .then_some(KlibIntrinsicShape {
        operation: if store {
            CompilerIntrinsic::UncheckedArraySet { array }
        } else {
            CompilerIntrinsic::UncheckedArrayGet { array }
        },
        kind: ExternalCallableKind::TopLevel,
        receiver: None,
        params,
        ret,
    })
}

#[cfg(test)]
mod tests {
    use super::super::tests::declaration;
    use super::super::{AnnotationApplication, AnnotationArgument, TargetIntrinsicPlatform};
    use super::*;

    #[test]
    fn native_unchecked_array_access_requires_the_dtoa_package_and_exact_operands() {
        let dtoa = crate::libraries::CallablePlacement::Package(type_name("kotlin/internal/dtoa"));
        let native = Some(TargetIntrinsicPlatform::Native);
        let gc_unsafe = |entry: &str| AnnotationApplication {
            identity: type_name("kotlin/native/internal/GCUnsafeCall"),
            arguments: vec![(
                "callee".to_owned(),
                AnnotationArgument::String(entry.to_owned()),
            )],
        };
        for (kind, element, class) in [
            ("Int", Ty::Int, "kotlin/Int"),
            ("Long", Ty::Long, "kotlin/Long"),
            ("Double", Ty::Double, "kotlin/Double"),
        ] {
            let array_class = format!("kotlin/{kind}Array");
            let array = Ty::array(element);
            let get_entry = format!("Kotlin_{kind}Array_get_without_BoundCheck");
            let set_entry = format!("Kotlin_{kind}Array_set_without_BoundCheck");
            let get_of = |array: &str, index: &str| {
                declaration("get", &[array, index], class, gc_unsafe(&get_entry))
            };
            let set_of = |value: &str, result: &str| {
                declaration(
                    "set",
                    &[array_class.as_str(), "kotlin/Int", value],
                    result,
                    gc_unsafe(&set_entry),
                )
            };
            let get = get_of(&array_class, "kotlin/Int");
            let set = set_of(class, "kotlin/Unit");
            assert_eq!(
                super::super::authenticate(native, dtoa, &get),
                Some(KlibIntrinsicShape {
                    operation: CompilerIntrinsic::UncheckedArrayGet { array },
                    kind: ExternalCallableKind::TopLevel,
                    receiver: None,
                    params: vec![array, Ty::Int],
                    ret: element,
                }),
                "{kind} get"
            );
            assert_eq!(
                super::super::authenticate(native, dtoa, &set),
                Some(KlibIntrinsicShape {
                    operation: CompilerIntrinsic::UncheckedArraySet { array },
                    kind: ExternalCallableKind::TopLevel,
                    receiver: None,
                    params: vec![array, Ty::Int, element],
                    ret: Ty::Unit,
                }),
                "{kind} set"
            );
            for rejected in [&get, &set] {
                assert!(
                    super::super::authenticate(None, dtoa, rejected).is_none(),
                    "{kind}"
                );
                assert!(
                    super::super::authenticate(
                        native,
                        crate::libraries::CallablePlacement::Package(type_name("kotlin")),
                        rejected
                    )
                    .is_none(),
                    "{kind}"
                );
            }
            // The entry names the one array kind it addresses.
            let other = if kind == "Int" { "Long" } else { "Int" };
            let wrong_array = get_of(&format!("kotlin/{other}Array"), "kotlin/Int");
            assert!(
                super::super::authenticate(native, dtoa, &wrong_array).is_none(),
                "{kind}"
            );
            let wide_index = get_of(&array_class, "kotlin/Long");
            assert!(
                super::super::authenticate(native, dtoa, &wide_index).is_none(),
                "{kind}"
            );
            let wrong_value = set_of("kotlin/Boolean", "kotlin/Unit");
            assert!(
                super::super::authenticate(native, dtoa, &wrong_value).is_none(),
                "{kind}"
            );
            let result_in_store = set_of(class, class);
            assert!(
                super::super::authenticate(native, dtoa, &result_in_store).is_none(),
                "{kind}"
            );
        }
    }
}
