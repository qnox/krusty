//! The runtime markers of Kotlin's reflection types: which one an `is` asks about, and which ones a
//! reference to a function or a property wears.

use krusty::types::TypeName;

/// The runtime marker an `is` against one of Kotlin's REFLECTION types asks about.
///
/// A property reference is an object of a type of its own — the generator emits one per property —
/// so the type written at the site is never the object's, exactly as for a function value. These
/// markers are what the two have in common. A `typeOf` object wears the runtime's one `KTypeImpl`
/// descriptor, which names the `KType` marker.
pub(crate) fn reflection_type_descriptor(owner: TypeName) -> Option<&'static str> {
    [
        (
            "kotlin/reflect/KAnnotatedElement",
            "kt_type_kannotated_element",
        ),
        (
            "kotlin/reflect/KDeclarationContainer",
            "kt_type_kdeclaration_container",
        ),
        ("kotlin/reflect/KFunction", "kt_type_kfunction"),
        ("kotlin/reflect/KCallable", "kt_type_kcallable"),
        ("kotlin/reflect/KType", "kt_type_ktype"),
        ("kotlin/reflect/KClassifier", "kt_type_kclassifier"),
        ("kotlin/reflect/KTypeParameter", "kt_type_ktype_parameter"),
        ("kotlin/reflect/KProperty", "kt_type_kproperty"),
        ("kotlin/reflect/KProperty0", "kt_type_kproperty0"),
        ("kotlin/reflect/KProperty1", "kt_type_kproperty1"),
        ("kotlin/reflect/KProperty2", "kt_type_kproperty2"),
        (
            "kotlin/reflect/KMutableProperty",
            "kt_type_kmutable_property",
        ),
        (
            "kotlin/reflect/KMutableProperty0",
            "kt_type_kmutable_property0",
        ),
        (
            "kotlin/reflect/KMutableProperty1",
            "kt_type_kmutable_property1",
        ),
        (
            "kotlin/reflect/KMutableProperty2",
            "kt_type_kmutable_property2",
        ),
    ]
    .into_iter()
    .find_map(|(classifier, descriptor)| owner.matches(classifier).then_some(descriptor))
}

/// The markers every reference to a callable wears: `KCallable` and the `KAnnotatedElement` it
/// extends.
pub(crate) const CALLABLE_REFERENCE_MARKERS: [&str; 2] =
    ["kt_type_kannotated_element", "kt_type_kcallable"];

/// Every marker a PROPERTY REFERENCE of this shape wears, flattened as `KType.interfaces` requires.
///
/// Kotlin's hierarchy is `KAnnotatedElement` → `KCallable` → `KProperty` → `KPropertyN`, with
/// `KMutableProperty` and `KMutablePropertyN` beside them for a `var`. An interface's own bases are
/// not walked at an `is`, so every one of them is named rather than only the most derived.
pub(crate) fn property_reference_markers(mutable: bool, arity: usize) -> Vec<&'static str> {
    let mut markers = CALLABLE_REFERENCE_MARKERS.to_vec();
    markers.push("kt_type_kproperty");
    markers.extend(match arity {
        0 => Some("kt_type_kproperty0"),
        1 => Some("kt_type_kproperty1"),
        2 => Some("kt_type_kproperty2"),
        _ => None,
    });
    if mutable {
        markers.push("kt_type_kmutable_property");
        markers.extend(match arity {
            0 => Some("kt_type_kmutable_property0"),
            1 => Some("kt_type_kmutable_property1"),
            2 => Some("kt_type_kmutable_property2"),
            _ => None,
        });
    }
    markers
}
