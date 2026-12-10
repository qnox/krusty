//! Annotation applications as Kotlin's IR serializer records them on a declaration.
//!
//! An application is a call of the annotation class's constructor whose arguments follow the
//! constructor's whole parameter list: an element the source omits is an absent argument, except
//! an omitted `vararg`, which is an empty array. Every retention is recorded, `SOURCE` included.

use super::body_tree::{BodyExprId, BodyKind, CallTarget, FunctionBody};
use super::inline_ir::BodyFacts;
use crate::backend::BackendClassifierSource;
use crate::ir::{AnnoValue, AppliedAnnotation, DeclarationAnnotations, IrConst};
use crate::metadata::semantic::KotlinType;
use crate::types::Ty;

/// One application, as the constructor call it is recorded by.
#[derive(Clone, Debug)]
pub(super) struct PreparedAnnotation {
    pub(super) body: FunctionBody,
    pub(super) call: BodyExprId,
}

/// The applications of `annotations`, or `None` when one of them is not an application this
/// writer records exactly: the declaration is then left unserialized.
pub(super) fn prepare(
    annotations: &DeclarationAnnotations,
    facts: &BodyFacts<'_>,
) -> Option<Vec<PreparedAnnotation>> {
    annotations
        .declared_applications()
        .iter()
        .map(|application| prepare_application(application, facts.classifiers))
        .collect()
}

/// The applications a property's own declaration records. `declared` are the identities of every
/// application the property states, wherever it lands: when the property's payload is not there to
/// account for them, or an application landed on its field or an accessor, whose declarations this
/// writer does not give annotations yet, the property is not written.
pub(super) fn prepare_property(
    declared: &[crate::types::TypeName],
    property: Option<&DeclarationAnnotations>,
    other_sites: &[Option<&DeclarationAnnotations>],
    facts: &BodyFacts<'_>,
) -> Option<Vec<PreparedAnnotation>> {
    if other_sites
        .iter()
        .flatten()
        .any(|site| site.declares_annotations())
    {
        return None;
    }
    match property {
        Some(property) => prepare(property, facts),
        None => declared.is_empty().then(Vec::new),
    }
}

fn prepare_application(
    application: &AppliedAnnotation,
    classifiers: &dyn BackendClassifierSource,
) -> Option<PreparedAnnotation> {
    let fact = classifiers.classifier(application.internal)?;
    let constructor = fact.annotation_constructor.as_ref()?;
    let class = &fact.klib_identity.as_ref()?.signature;
    // Without a written form there is no telling which elements the application states.
    let written = application.written_order.as_ref()?;
    let parameters = constructor
        .elements
        .iter()
        .map(|(_, ty)| element_type(*ty))
        .collect::<Option<Vec<_>>>()?;
    let signature =
        super::class_ir::constructor_signature_with_vararg(class, &parameters, constructor.vararg);
    let mut body = FunctionBody::default();
    let mut arguments = Vec::with_capacity(constructor.elements.len());
    for (index, (name, ty)) in constructor.elements.iter().enumerate() {
        let stated = application
            .values
            .iter()
            .position(|(element, _)| element == &**name)
            .filter(|position| written.iter().any(|at| usize::from(*at) == *position));
        let argument = match (stated, constructor.vararg == Some(index)) {
            (Some(position), _) => value(&mut body, *ty, &application.values[position].1)?,
            (None, true) => vararg(&mut body, *ty, &[])?,
            (None, false) => body.push(*ty, BodyKind::Absent),
        };
        arguments.push(argument);
    }
    let call = body.push(
        Ty::obj_args_name(application.internal, &[]),
        BodyKind::ConstructorCall {
            target: CallTarget::Public(signature),
            constructor_type_arguments: 0,
            type_arguments: Vec::new(),
            arguments,
            origin: None,
        },
    );
    Some(PreparedAnnotation { body, call })
}

/// The argument of the element of type `ty` that states `argument`.
fn value(body: &mut FunctionBody, ty: Ty, argument: &AnnoValue) -> Option<BodyExprId> {
    match argument {
        AnnoValue::Const(constant @ IrConst::String(text)) if ty == Ty::String => {
            text.as_str()?;
            Some(body.push(Ty::String, BodyKind::Const(constant.clone())))
        }
        AnnoValue::Enum(classifier, name) if ty.kotlin_class_internal() == Some(*classifier) => {
            Some(body.push(
                ty,
                BodyKind::GetEnumValue {
                    classifier: *classifier,
                    name: name.as_str().into(),
                },
            ))
        }
        AnnoValue::Array(elements) => vararg(body, ty, elements),
        _ => None,
    }
}

/// An array of strings, the one array an element declares in this slice.
fn vararg(body: &mut FunctionBody, ty: Ty, elements: &[AnnoValue]) -> Option<BodyExprId> {
    let element = string_array_element(ty)?;
    let elements = elements
        .iter()
        .map(|element| Some((value(body, Ty::String, element)?, false)))
        .collect::<Option<Vec<_>>>()?;
    Some(body.push(ty, BodyKind::Vararg { element, elements }))
}

/// `String` when `ty` is `Array<out String>`.
fn string_array_element(ty: Ty) -> Option<Ty> {
    let element = ty.array_elem()?;
    let element = match element.kind() {
        crate::types::TyKind::OutProjection(inner) => inner,
        _ => element,
    };
    (element == Ty::String).then_some(element)
}

/// The type an annotation element's constructor parameter is signed by: a class without type
/// arguments, or an array of strings.
fn element_type(ty: Ty) -> Option<KotlinType> {
    if string_array_element(ty).is_some() {
        return Some(KotlinType::Class {
            internal: "kotlin/Array".to_owned(),
            args: vec![KotlinType::OutProjection(Box::new(KotlinType::class(
                "kotlin/String",
            )))],
            nullable: false,
            shape: Default::default(),
        });
    }
    let crate::types::TyKind::Obj(class, arguments) = ty.kind() else {
        return None;
    };
    // The mangler takes a class's spelling; this is the signature boundary.
    arguments
        .is_empty()
        .then(|| KotlinType::class(class.render()))
}
