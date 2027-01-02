//! Pure implementations: Java classes that kotlinc treats as implementing a Kotlin mutable
//! collection interface purely, so they state its type arguments rigidly. A class is one when the
//! platform's map pairs it with that interface (`FakePureImplementationsProvider`: `ArrayList` with
//! `MutableList`) or when it says so itself with `@kotlin.jvm.PurelyImplements`. kotlinc then gives
//! the class the interface over its own type variables as a rigid supertype, so
//! `ArrayList<String>.add(null)` is rejected although the Java edge's own `E!` would accept it. The
//! map is the same at every language version. `ConcurrentMapPurelyImplemented` additionally makes
//! the concurrent maps purely implement `ConcurrentMap`.

use crate::jvm::classreader::ClassInfo;
use crate::jvm::jvm_libraries::parse_class_gsig;
use crate::types::{AnnotationValue, ResolvedAnnotation, Ty, TypeName, TypeNameList};

const PURE_IMPLEMENTATIONS: [(&str, &str); 10] = [
    ("java/util/ArrayList", "kotlin/collections/MutableList"),
    ("java/util/LinkedList", "kotlin/collections/MutableList"),
    ("java/util/HashSet", "kotlin/collections/MutableSet"),
    ("java/util/LinkedHashSet", "kotlin/collections/MutableSet"),
    ("java/util/TreeSet", "kotlin/collections/MutableSet"),
    ("java/util/HashMap", "kotlin/collections/MutableMap"),
    ("java/util/LinkedHashMap", "kotlin/collections/MutableMap"),
    ("java/util/TreeMap", "kotlin/collections/MutableMap"),
    (
        "java/util/concurrent/ConcurrentHashMap",
        "kotlin/collections/MutableMap",
    ),
    (
        "java/util/concurrent/ConcurrentSkipListMap",
        "kotlin/collections/MutableMap",
    ),
];

/// The Java classes `ConcurrentMapPurelyImplemented` (KTLC-416) makes purely implement
/// `java.util.concurrent.ConcurrentMap`, as the platform's map already pairs them with `MutableMap`.
const CONCURRENT_MAP_IMPLEMENTATIONS: [&str; 2] = [
    "java/util/concurrent/ConcurrentHashMap",
    "java/util/concurrent/ConcurrentSkipListMap",
];

/// The Kotlin interface the Java class `class` purely implements, from the platform's map or the
/// class's own `@PurelyImplements("kotlin.collections.MutableList")`.
fn purely_implemented_interface(
    class: TypeName,
    annotations: &[ResolvedAnnotation],
) -> Option<TypeName> {
    if let Some((_, interface)) = PURE_IMPLEMENTATIONS
        .iter()
        .find(|(implementation, _)| class.matches(implementation))
    {
        return Some(crate::types::type_name(interface));
    }
    let annotation = annotations
        .iter()
        .find(|annotation| annotation.annotation.matches("kotlin/jvm/PurelyImplements"))?;
    match annotation.arguments.first() {
        // The annotation names the interface by its qualified name, an external format.
        Some((_, AnnotationValue::String(qualified))) => qualified
            .as_str()
            .map(|qualified| crate::types::type_name(&qualified.replace('.', "/"))),
        _ => None,
    }
}

/// Whether kotlinc treats the Java class `info` as purely implementing a Kotlin mutable collection
/// interface: a class that does is typed over rigid type variables, where any other Java class's
/// variables are platform types.
pub fn purely_implements_mapped_collection(info: &ClassInfo) -> bool {
    pure_collection(info, &info.annotations)
}

/// Whether `info` is one of the JDK collections kotlinc knows to be a pure implementation
/// (`java.util.ArrayList`), as opposed to a class that only states it with `@PurelyImplements`.
pub fn is_pure_jdk_collection(info: &ClassInfo) -> bool {
    pure_collection(info, &[])
}

fn pure_collection(info: &ClassInfo, annotations: &[ResolvedAnnotation]) -> bool {
    let formals = info
        .signature
        .as_deref()
        .and_then(parse_class_gsig)
        .map_or(0, |(formals, _, _)| formals.len());
    purely_implemented_collection(info.this_class, annotations, formals).is_some()
}

/// The mapped collection interface `class` purely implements over its own `formal_count` type
/// variables. An interface whose arity the class's variables do not match is not implemented
/// purely.
pub(super) fn purely_implemented_collection(
    class: TypeName,
    annotations: &[ResolvedAnnotation],
    formal_count: usize,
) -> Option<TypeName> {
    let interface = purely_implemented_interface(class, annotations)?;
    let collection = super::jvm_class_map::mapped_collection(interface)?;
    let arity = match collection.kind {
        crate::types::CollectionKind::Map | crate::types::CollectionKind::MapEntry => 2,
        _ => 1,
    };
    (formal_count == arity).then_some(interface)
}

/// `interface` applied to the class's own type variables, each bounded by the nullable upper end of
/// its Java bound, as a rigid supertype.
fn rigid_application(interface: TypeName, formals: &[String], bounds: &[Vec<Ty>]) -> Ty {
    let arguments = formals
        .iter()
        .enumerate()
        .map(|(index, formal)| {
            let bound = bounds
                .get(index)
                .and_then(|bounds| bounds.first())
                .copied()
                .unwrap_or_else(|| Ty::obj("kotlin/Any"));
            Ty::ty_param(formal, Ty::nullable(bound.platform_lower_bound()))
        })
        .collect::<Vec<_>>();
    Ty::obj_args_name(interface, &arguments)
}

/// The rigid supertypes a pure implementation gains: the purely implemented interface applied to
/// the class's own type variables, and `ConcurrentMap` for a concurrent map when
/// `concurrent_maps` (`ConcurrentMapPurelyImplemented`) is on. A mapped collection interface whose
/// arity the class's variables do not match gains nothing.
pub(super) fn purely_implemented_supertypes(
    class: TypeName,
    annotations: &[ResolvedAnnotation],
    formals: &[String],
    bounds: &[Vec<Ty>],
    concurrent_maps: bool,
) -> Vec<Ty> {
    let mut supertypes = Vec::new();
    if let Some(interface) = purely_implemented_collection(class, annotations, formals.len()) {
        supertypes.push(rigid_application(interface, formals, bounds));
    }
    if concurrent_maps
        && formals.len() == 2
        && CONCURRENT_MAP_IMPLEMENTATIONS
            .iter()
            .any(|implementation| class.matches(implementation))
    {
        supertypes.push(rigid_application(
            crate::types::type_name("java/util/concurrent/ConcurrentMap"),
            formals,
            bounds,
        ));
    }
    supertypes
}

/// kotlinc gives a pure implementation the interfaces it purely implements as supertypes of its
/// own, where no Java edge already names that interface.
pub(super) fn add_missing_supertypes(supertypes: &mut TypeNameList, purely_implemented: &[Ty]) {
    for interface in purely_implemented
        .iter()
        .copied()
        .filter_map(Ty::obj_internal)
    {
        if !supertypes.iter_ids().any(|supertype| {
            super::jvm_class_map::type_names_map_to_same_jvm_internal(supertype, interface)
        }) {
            supertypes.push_name(interface);
        }
    }
}
