//! kotlinc's frontend rule `SERIALIZER_NOT_FOUND`: every type a serializable class's element
//! names must have a serializer.
//!
//! Each element's type is walked from its root. A type that has a serializer passes the question on
//! to its type arguments, whose serializers it is built over; one that has none is reported where
//! the source writes it, and its arguments are not asked about. Nothing is reported for a type no
//! source writes.
//!
//! A type has a serializer when its use names one (`@Serializable(with = …)`, `@Contextual`,
//! `@Polymorphic`), when the file applies one to it, when it is a type parameter or a function
//! type, when its classifier is an interface, an enum or `@Serializable` (directly or through a
//! `@MetaSerializable` annotation), or when the runtime provides one for it.

use crate::libraries::TypeKind;
use crate::plugins::{FrontendClassCheckContext, FrontendPluginDiagnostic, FrontendTypeUse};
use crate::types::{type_name, AnnotationValue, TypeName};

use super::constructed_standard_serializers::constructed_standard_serializer;
use super::element_serializer::{builtin_element_key, is_reference_array};
use super::generated_classifier::serializable_by_plugin;
use super::{SERIALIZABLE_FQ, TRANSIENT_FQ};

const CONTEXTUAL_FQ: &str = "kotlinx/serialization/Contextual";
const POLYMORPHIC_FQ: &str = "kotlinx/serialization/Polymorphic";
const META_SERIALIZABLE_FQ: &str = "kotlinx/serialization/MetaSerializable";
const USE_CONTEXTUAL_FQ: &str = "kotlinx/serialization/UseContextualSerialization";

/// Classifiers the runtime serializes that the element-serializer derivation does not construct
/// yet; kotlinc accepts an element of each.
const RUNTIME_SERIALIZED: &[&str] = &[
    "kotlin/Unit",
    "kotlin/Nothing",
    "kotlin/UByteArray",
    "kotlin/UShortArray",
    "kotlin/UIntArray",
    "kotlin/ULongArray",
    "kotlin/collections/ArrayList",
    "kotlin/collections/HashSet",
    "kotlin/collections/LinkedHashSet",
    "kotlin/collections/HashMap",
    "kotlin/collections/LinkedHashMap",
    "java/util/ArrayList",
    "java/util/HashSet",
    "java/util/LinkedHashSet",
    "java/util/HashMap",
    "java/util/LinkedHashMap",
];

pub(super) fn missing_serializers(
    ctx: &FrontendClassCheckContext<'_>,
) -> Vec<FrontendPluginDiagnostic> {
    let mut diagnostics = Vec::new();
    if ctx.kind != TypeKind::Class
        || !serializable_by_plugin(ctx.annotations, ctx.annotation_class_arguments)
    {
        return diagnostics;
    }
    let contextual = contextual_classifiers(ctx);
    // A property that names how it is serialized needs no serializer of its type's own.
    let own_serializer = type_name(SERIALIZABLE_FQ);
    let transient = type_name(TRANSIENT_FQ);
    let run_time = [CONTEXTUAL_FQ, POLYMORPHIC_FQ].map(type_name);
    for property in ctx.properties {
        let has = |annotation| property.annotations.contains(&annotation);
        if !property.has_backing_field || has(transient) {
            continue;
        }
        if run_time.into_iter().any(has) {
            // kotlinc's checker leaves the class at such a property once it has reported
            // something. With nothing reported yet it leaves too, and its backend then crashes on
            // a later element with no serializer; report that element instead.
            if !diagnostics.is_empty() {
                break;
            }
            continue;
        }
        if has(own_serializer) {
            continue;
        }
        if let Some(type_use) = &property.type_use {
            check(ctx, &contextual, type_use, &mut diagnostics);
        }
    }
    diagnostics
}

fn contextual_classifiers(ctx: &FrontendClassCheckContext<'_>) -> Vec<TypeName> {
    fn classes(value: &AnnotationValue, out: &mut Vec<TypeName>) {
        match value {
            AnnotationValue::Class(ty) => out.extend(ty.kotlin_class_internal()),
            AnnotationValue::Array(values) => values.iter().for_each(|value| classes(value, out)),
            _ => {}
        }
    }
    let use_contextual = type_name(USE_CONTEXTUAL_FQ);
    let mut contextual = Vec::new();
    for (_, value) in ctx
        .file_annotations
        .iter()
        .filter(|application| application.annotation == use_contextual)
        .flat_map(|application| &application.arguments)
    {
        classes(value, &mut contextual);
    }
    contextual
}

fn check(
    ctx: &FrontendClassCheckContext<'_>,
    contextual: &[TypeName],
    type_use: &FrontendTypeUse,
    diagnostics: &mut Vec<FrontendPluginDiagnostic>,
) {
    let annotated = |name: &str| type_use.annotations.contains(&type_name(name));
    // The module's serializer for the type is looked up at run time, whatever its arguments are.
    if annotated(CONTEXTUAL_FQ) || annotated(POLYMORPHIC_FQ) {
        return;
    }
    if let Some(classifier) = &type_use.classifier {
        if contextual.contains(&classifier.name) {
            return;
        }
        let serializable = type_name(SERIALIZABLE_FQ);
        let found = annotated(SERIALIZABLE_FQ)
            || ctx.file_served_classifiers.contains(&classifier.name)
            || matches!(classifier.kind, TypeKind::Interface | TypeKind::Enum)
            || classifier.annotations.contains(&serializable)
            || classifier
                .meta_annotations
                .contains(&type_name(META_SERIALIZABLE_FQ))
            || builtin_element_key(&type_use.ty).is_some()
            || constructed_standard_serializer(classifier.name).is_some()
            || is_reference_array(classifier.name)
            || RUNTIME_SERIALIZED
                .iter()
                .any(|name| classifier.name == type_name(name));
        if !found {
            if let Some(span) = type_use.span {
                diagnostics.push(FrontendPluginDiagnostic::error(
                    span,
                    format!(
                        "serializer was not found for type '{}'. To use a context serializer as \
                         the fallback, explicitly annotate type or property with '@Contextual'.",
                        type_use.rendered
                    ),
                ));
            }
            return;
        }
    }
    // kotlinc asks a `*` of a polymorphic base of the program's own for no serializer.
    let polymorphic = type_use.classifier.as_ref().is_some_and(|classifier| {
        (classifier.is_abstract || classifier.kind == TypeKind::Interface)
            && constructed_standard_serializer(classifier.name).is_none()
    });
    for argument in &type_use.arguments {
        if argument.star && polymorphic {
            continue;
        }
        check(ctx, contextual, argument, diagnostics);
    }
}
