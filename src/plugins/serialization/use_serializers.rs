//! `@file:UseSerializers(S::class, ...)`: serializers a file applies to every property type they
//! serve. The annotation targets files only.
//!
//! A serializer serves the type its `KSerializer<T>` applied supertype names. The annotation makes every occurrence of `T` or `T?` inside a serializable
//! property's declared type (the type itself, or a type argument at any depth) use that serializer,
//! as if the occurrence had been written `@Serializable(with = S::class) T`. This module rewrites
//! the property's checked declared spelling that way, so the element-serializer derivation, which
//! already honours a type-use `@Serializable(with = ...)`, is the one place that selects and
//! constructs it. A serializer the type itself names, and an explicit `@Contextual` property, keep
//! precedence.

use crate::ir::{IrFile, Spelled, TypeUseAnnotation};
use crate::plugins::{FileServedClasses, FrontendFileTypeClass};
use crate::types::{
    type_name, AnnotationSemanticFacts, AnnotationValue, ResolvedAnnotation, Ty, TypeName,
};

use super::{KSERIALIZER_FQ, SERIALIZABLE_FQ};

const USE_SERIALIZERS_FQ: &str = "kotlinx/serialization/UseSerializers";

/// One entry of the file's serializer registry: the serializer, keyed by the classifier it serves
/// and the nullability of the served type (`KSerializer<Token>` and `KSerializer<Token?>` are
/// distinct keys).
#[derive(Clone, Copy)]
pub(super) struct UsedSerializer {
    serializer: TypeName,
    served: TypeName,
    nullable: bool,
}

/// The serializers the file names through `@UseSerializers`, in the order it lists them, keyed as
/// the file registry is: a later entry for the same served classifier and nullability replaces an
/// earlier one (see [`serializer_for`]). The frontend states the type each listed class serves,
/// wherever it is declared; one whose served type is no classifier serves nothing. A generic
/// serializer serves its classifier; its type arguments come from each occurrence.
pub(super) fn used_serializers(ir: &IrFile) -> Vec<UsedSerializer> {
    served_classes(ir)
        .iter()
        .filter_map(|&(serializer, served)| {
            Some(UsedSerializer {
                serializer,
                served: served.non_null().kotlin_class_internal()?,
                nullable: served.is_nullable(),
            })
        })
        .collect()
}

fn served_classes(ir: &IrFile) -> &[(TypeName, Ty)] {
    ir.plugin_facts
        .get::<FileServedClasses>()
        .map_or(&[], |served| &served.0)
}

/// Every serializer the file applies, for the facts read about the ones declared elsewhere.
pub(crate) fn used_serializer_classes(ir: &IrFile) -> impl Iterator<Item = TypeName> + '_ {
    served_classes(ir).iter().map(|&(serializer, _)| serializer)
}

/// Record `@Serializable(with = S::class)` on every node of `spelled` whose type `ty` an applied
/// serializer serves and whose own type-use annotations name no serializer. `contextual` withholds
/// the root: an explicitly `@Contextual` property is serialized contextually.
pub(super) fn apply(spelled: &mut Spelled, ty: Ty, used: &[UsedSerializer], contextual: bool) {
    apply_node(spelled, ty, used, contextual);
}

fn apply_node(spelled: &mut Spelled, ty: Ty, used: &[UsedSerializer], withheld: bool) {
    let arguments = ty.non_null().type_args();
    if spelled.args.len() < arguments.len() {
        spelled.args.resize_with(arguments.len(), Spelled::default);
    }
    for (node, argument) in spelled.args.iter_mut().zip(arguments) {
        let argument = match argument.kind() {
            crate::types::TyKind::OutProjection(inner)
            | crate::types::TyKind::InProjection(inner) => inner,
            _ => *argument,
        };
        apply_node(node, argument, used, false);
    }
    if withheld || names_serializer(spelled) {
        return;
    }
    if let Some(applied) = serializer_for(used, ty) {
        spelled
            .annotations
            .push(TypeUseAnnotation::Checked(serializable_with(
                applied.serializer,
            )));
    }
}

/// `@Serializable(with = serializer::class)`.
fn serializable_with(serializer: TypeName) -> ResolvedAnnotation {
    ResolvedAnnotation {
        annotation: type_name(SERIALIZABLE_FQ),
        arguments: vec![(
            "with".to_string(),
            AnnotationValue::Class(Ty::obj_name(serializer)),
        )],
        facts: AnnotationSemanticFacts::default(),
        written: None,
    }
}

/// Every serializer the file's `@UseSerializers` lists, as the frontend selects constructors.
pub(super) fn file_type_classes(applications: &[ResolvedAnnotation]) -> Vec<FrontendFileTypeClass> {
    let use_serializers = type_name(USE_SERIALIZERS_FQ);
    applications
        .iter()
        .filter(|application| application.annotation == use_serializers)
        .flat_map(|application| &application.arguments)
        .flat_map(|(_, value)| listed_classes(value))
        .map(|classifier| FrontendFileTypeClass {
            classifier,
            served_through: type_name(KSERIALIZER_FQ),
            application: serializable_with(classifier),
        })
        .collect()
}

fn listed_classes(value: &AnnotationValue) -> Vec<TypeName> {
    match value {
        AnnotationValue::Class(ty) => ty.kotlin_class_internal().into_iter().collect(),
        AnnotationValue::Array(values) => values.iter().flat_map(listed_classes).collect(),
        _ => Vec::new(),
    }
}

/// The registry's serializer for `ty`: the exact (classifier, nullability) key first, the latest
/// entry winning; a nullable use then falls back to the non-null key. A non-null use never takes a
/// nullable entry.
fn serializer_for(used: &[UsedSerializer], ty: Ty) -> Option<&UsedSerializer> {
    let served = ty.non_null().kotlin_class_internal()?;
    let latest = |nullable: bool| {
        used.iter()
            .rev()
            .find(|entry| entry.served == served && entry.nullable == nullable)
    };
    latest(ty.is_nullable()).or_else(|| {
        if ty.is_nullable() {
            latest(false)
        } else {
            None
        }
    })
}

fn names_serializer(spelled: &Spelled) -> bool {
    super::type_argument_serializers::named_serializer(spelled).is_some()
}
