//! Annotation applications as Kotlin's IR serializer records them on a declaration.
//!
//! An application is a call of the annotation class's constructor whose arguments follow the
//! constructor's whole parameter list: an element the source omits is an absent argument, except
//! an omitted `vararg`, which is an empty array. Every retention is recorded, `SOURCE` included.

use super::body_tree::{BodyExprId, BodyKind, CallTarget, FunctionBody, ModuleFunctions};
use super::inline_ir::BodyFacts;
use crate::ir::{AnnoValue, AppliedAnnotation, DeclarationAnnotations, IrConst};
use crate::metadata::semantic::KotlinType;
use crate::types::Ty;

/// One application, as the constructor call it is recorded by.
#[derive(Clone, Debug)]
pub(super) struct PreparedAnnotation {
    pub(super) body: FunctionBody,
    pub(super) call: BodyExprId,
}

impl PreparedAnnotation {
    /// Whether the application's constructor call links to the module's other files.
    fn links(&self, module: &ModuleFunctions) -> bool {
        self.body.links(module)
    }
}

/// Whether every application in `annotations` links to the module's other files: an annotation
/// class another file of the module declares is called through the signature that file publishes.
pub(super) fn all_link(annotations: &[PreparedAnnotation], module: &ModuleFunctions) -> bool {
    annotations
        .iter()
        .all(|annotation| annotation.links(module))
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
        .map(|application| prepare_application(application, facts))
        .collect()
}

/// The applications a property's own declaration records. `declared` are the identities of every
/// application the property states, wherever it lands: when the property's payload is not there to
/// account for them (beyond the `elsewhere` that land on its accessors and field, written there), or
/// an application landed on a site this writer does not give annotations yet, the property is not
/// written.
pub(super) fn prepare_property(
    declared: &[crate::types::TypeName],
    property: Option<&DeclarationAnnotations>,
    other_sites: &[Option<&DeclarationAnnotations>],
    // The applications `declared` counts that land on the accessors and the field, which are
    // written there.
    elsewhere: usize,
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
        None => (declared.len() == elsewhere).then(Vec::new),
    }
}

/// What a property's accessors state: the getter's and the setter's own applications and those on
/// the setter's value parameter.
pub(super) struct PreparedAccessorAnnotations {
    pub(super) getter: Vec<PreparedAnnotation>,
    pub(super) setter: Vec<PreparedAnnotation>,
    pub(super) setter_parameter: Vec<PreparedAnnotation>,
}

/// The applications a property's accessors state. A setter's, or its parameter's, on a property
/// that has no setter leaves the property unwritten.
pub(super) fn prepare_accessors(
    accessors: Option<&crate::ir::AccessorAnnotations>,
    has_setter: bool,
    facts: &BodyFacts<'_>,
) -> Option<PreparedAccessorAnnotations> {
    let Some(accessors) = accessors else {
        return Some(PreparedAccessorAnnotations {
            getter: Vec::new(),
            setter: Vec::new(),
            setter_parameter: Vec::new(),
        });
    };
    if !has_setter
        && (accessors.setter.declares_annotations()
            || accessors.setter_parameter.declares_annotations())
    {
        return None;
    }
    Some(PreparedAccessorAnnotations {
        getter: prepare(&accessors.getter, facts)?,
        setter: prepare(&accessors.setter, facts)?,
        setter_parameter: prepare(&accessors.setter_parameter, facts)?,
    })
}

/// The applications a property's backing field states.
pub(super) fn prepare_field(
    field: Option<&DeclarationAnnotations>,
    facts: &BodyFacts<'_>,
) -> Option<Vec<PreparedAnnotation>> {
    field.map_or_else(|| Some(Vec::new()), |field| prepare(field, facts))
}

fn prepare_application(
    application: &AppliedAnnotation,
    facts: &BodyFacts<'_>,
) -> Option<PreparedAnnotation> {
    let mut body = FunctionBody::default();
    let call = application_call(&mut body, application, facts)?;
    Some(PreparedAnnotation { body, call })
}

/// The constructor call `application` is, in `body`.
fn application_call(
    body: &mut FunctionBody,
    application: &AppliedAnnotation,
    facts: &BodyFacts<'_>,
) -> Option<BodyExprId> {
    let classifiers = facts.classifiers;
    let fact = classifiers.classifier(application.internal)?;
    let constructor = fact.annotation_constructor.as_ref()?;
    // Without a written form there is no telling which elements the application states.
    let written = application.written_order.as_ref()?;
    let parameters = constructor
        .elements
        .iter()
        .map(|(_, ty)| element_type(*ty))
        .collect::<Option<Vec<_>>>()?;
    // A dependency's annotation class carries the identity its provider published. One this module
    // declares is signed by the file that declares it, which may be a file written later.
    let target = match fact.klib_identity.as_ref() {
        Some(identity) => CallTarget::Public(super::class_ir::constructor_signature_with_vararg(
            &identity.signature,
            &parameters,
            constructor.vararg,
        )),
        None => CallTarget::ModuleConstructor {
            class: application.internal,
            parameters,
            vararg: constructor.vararg,
        },
    };
    let mut arguments = Vec::with_capacity(constructor.elements.len());
    for (index, (name, ty)) in constructor.elements.iter().enumerate() {
        let stated = application
            .values
            .iter()
            .position(|(element, _)| element == &**name)
            .filter(|position| written.iter().any(|at| usize::from(*at) == *position));
        let argument = match (stated, constructor.vararg == Some(index)) {
            (Some(position), _) => value(body, *ty, &application.values[position].1, facts)?,
            (None, true) => vararg(body, *ty, &[], facts)?,
            (None, false) => body.push(*ty, BodyKind::Absent),
        };
        arguments.push(argument);
    }
    Some(body.push(
        Ty::obj_args_name(application.internal, &[]),
        BodyKind::ConstructorCall {
            target,
            constructor_type_arguments: 0,
            type_arguments: Vec::new(),
            arguments,
            origin: None,
        },
    ))
}

/// The argument of the element of type `ty` that states `argument`.
fn value(
    body: &mut FunctionBody,
    ty: Ty,
    argument: &AnnoValue,
    facts: &BodyFacts<'_>,
) -> Option<BodyExprId> {
    let declared = ty.non_null();
    match argument {
        AnnoValue::Const(constant @ IrConst::String(text)) if declared == Ty::String => {
            text.as_str()?;
            Some(body.push(Ty::String, BodyKind::Const(constant.clone())))
        }
        AnnoValue::Enum {
            classifier, name, ..
        } if declared.kotlin_class_internal() == Some(*classifier) => Some(body.push(
            declared,
            BodyKind::GetEnumValue {
                classifier: *classifier,
                name: name.as_str().into(),
            },
        )),
        AnnoValue::Const(constant) if constant_matches(constant, declared) => {
            Some(body.push(declared, BodyKind::Const(constant.clone())))
        }
        AnnoValue::Class(referenced) => {
            let class = referenced.kotlin_class_internal()?;
            let reference = Ty::obj_args_name(
                crate::types::type_name("kotlin/reflect/KClass"),
                &[*referenced],
            );
            Some(body.push(
                reference,
                BodyKind::ClassReference {
                    class,
                    class_type: *referenced,
                },
            ))
        }
        AnnoValue::Annotation(nested)
            if declared.kotlin_class_internal() == Some(nested.internal) =>
        {
            application_call(body, nested, facts)
        }
        AnnoValue::Array(elements) => vararg(body, declared, elements, facts),
        _ => None,
    }
}

/// An array argument of the reference array type `ty`.
fn vararg(
    body: &mut FunctionBody,
    ty: Ty,
    elements: &[AnnoValue],
    facts: &BodyFacts<'_>,
) -> Option<BodyExprId> {
    let element = array_element(ty)?;
    let elements = elements
        .iter()
        .map(|argument| Some((value(body, element, argument, facts)?, false)))
        .collect::<Option<Vec<_>>>()?;
    Some(body.push(ty, BodyKind::Vararg { element, elements }))
}

/// Whether the constant is one the tables write and `ty` is its own type.
fn constant_matches(constant: &IrConst, ty: Ty) -> bool {
    match constant {
        IrConst::Boolean(_) => ty == Ty::Boolean,
        IrConst::Byte(_) => ty == Ty::Byte,
        IrConst::Short(_) => ty == Ty::Short,
        IrConst::Float(_) => ty == Ty::Float,
        IrConst::Int(_) => ty == Ty::Int,
        IrConst::Long(_) => ty == Ty::Long,
        IrConst::Double(_) => ty == Ty::Double,
        IrConst::Char(_) => ty == Ty::Char,
        _ => false,
    }
}

/// The element type of the signed primitive array type `ty` (`IntArray`), or of the reference array
/// type `ty` (`Array<out E>`, or `Array<E>`).
fn array_element(ty: Ty) -> Option<Ty> {
    if ty.is_unsigned_array() {
        return None;
    }
    let element = ty.array_elem()?;
    Some(match element.kind() {
        crate::types::TyKind::OutProjection(inner) => inner,
        _ => element,
    })
}

/// The type an annotation element's constructor parameter is signed by.
fn element_type(ty: Ty) -> Option<KotlinType> {
    use crate::types::TyKind;
    let (inner, nullable) = match ty.kind() {
        TyKind::Nullable(inner) => (inner, true),
        _ => (ty, false),
    };
    let TyKind::Obj(class, arguments) = inner.kind() else {
        return None;
    };
    let args = arguments
        .iter()
        .map(|argument| match argument.kind() {
            TyKind::OutProjection(inner) => {
                Some(KotlinType::OutProjection(Box::new(element_type(inner)?)))
            }
            TyKind::InProjection(inner) => {
                Some(KotlinType::InProjection(Box::new(element_type(inner)?)))
            }
            TyKind::StarProjection(_) => Some(KotlinType::Star),
            _ => element_type(*argument),
        })
        .collect::<Option<Vec<_>>>()?;
    // The mangler takes a class's spelling; this is the signature boundary.
    Some(KotlinType::Class {
        internal: class.render().to_owned(),
        args,
        nullable,
        shape: Default::default(),
    })
}
