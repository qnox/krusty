//! The annotations of a declaration: each names its class and the arguments the application wrote,
//! which the host makes the call of the annotation class's one constructor, as kotlinc's IR has it.
//! That is the same for a Kotlin and a Java annotation class.

use krusty_plugin_api::ir::{
    AnnotationArgumentIr, AnnotationIr, AnnotationValueIr, AnnotationValueKind, Constant, Span,
};

use crate::fir::{DeclarationId, PropertyAccessor, ResolvedModuleIndex};
use crate::plugin_types::{class_name, identity, TypeParameters};
use crate::types::{AnnotationValue, PropertyAnnotationSite, ResolvedAnnotation, TypeName};

/// The annotations of `declaration`, which wrote `written` of them, in the order it wrote them.
/// `span` is where their arguments are placed. The refusal is what the plugin IR does not cover.
pub(super) fn encode_annotations(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
    written: usize,
    span: Span,
) -> Result<Vec<AnnotationIr>, String> {
    encode_applied(
        index.declaration_applied_annotations(declaration),
        written,
        span,
    )
}

/// [`encode_annotations`] for the value parameter at `position` of `callable`.
pub(super) fn encode_parameter_annotations(
    index: &ResolvedModuleIndex,
    callable: DeclarationId,
    position: u32,
    written: usize,
    span: Span,
) -> Result<Vec<AnnotationIr>, String> {
    encode_applied(
        index.parameter_applied_annotations(callable, position),
        written,
        span,
    )
}

/// Refuses a `setparam:` application among those `written` on a property: it goes on the setter's
/// parameter, which the plugin IR does not carry, so it is in none of the lists split from here.
pub(super) fn refuse_setter_parameter(written: &[ResolvedAnnotation]) -> Result<(), String> {
    let targets_it = written.iter().any(|annotation| {
        annotation.written.as_ref().is_some_and(|written| {
            written.use_site == Some(PropertyAnnotationSite::SetterParameter)
        })
    });
    if targets_it {
        return Err("a `setparam:` annotation".into());
    }
    Ok(())
}

/// The annotations on each part of a property.
pub(super) struct PropertyAnnotations {
    pub(super) property: Vec<AnnotationIr>,
    pub(super) field: Vec<AnnotationIr>,
    pub(super) getter: Vec<AnnotationIr>,
    pub(super) setter: Vec<AnnotationIr>,
}

/// The annotations the compiler put on the parts of `declaration`.
pub(super) fn encode_property_annotations(
    index: &ResolvedModuleIndex,
    declaration: DeclarationId,
    span: Span,
) -> Result<PropertyAnnotations, String> {
    let site = |site| {
        encode_list(
            index.property_site_applied_annotations(declaration, site),
            span,
        )
    };
    let accessor = |accessor| {
        encode_list(
            index.property_accessor_applied_annotations(declaration, accessor),
            span,
        )
    };
    Ok(PropertyAnnotations {
        property: site(PropertyAnnotationSite::Property)?,
        field: site(PropertyAnnotationSite::Field)?,
        getter: accessor(PropertyAccessor::Getter)?,
        setter: accessor(PropertyAccessor::Setter)?,
    })
}

/// [`encode_annotations`] for the parameter at `position` of the primary constructor `callable`
/// that declares `property`: the compiler checked `written` annotations on it, and these are the
/// ones it put on the parameter itself.
pub(super) fn encode_property_parameter_annotations(
    index: &ResolvedModuleIndex,
    callable: DeclarationId,
    position: u32,
    property: DeclarationId,
    written: usize,
    span: Span,
) -> Result<Vec<AnnotationIr>, String> {
    let applied = index.parameter_applied_annotations(callable, position);
    if applied.len() != written {
        return Err("an annotation the compiler did not keep".into());
    }
    refuse_setter_parameter(applied)?;
    encode_list(
        index.property_site_applied_annotations(property, PropertyAnnotationSite::ValueParameter),
        span,
    )
}

fn encode_list(applied: &[ResolvedAnnotation], span: Span) -> Result<Vec<AnnotationIr>, String> {
    applied
        .iter()
        .map(|annotation| encode_annotation(annotation, span))
        .collect()
}

fn encode_applied(
    applied: &[ResolvedAnnotation],
    written: usize,
    span: Span,
) -> Result<Vec<AnnotationIr>, String> {
    if applied.len() != written {
        return Err("an annotation the compiler did not keep".into());
    }
    encode_list(applied, span)
}

fn encode_annotation(annotation: &ResolvedAnnotation, span: Span) -> Result<AnnotationIr, String> {
    encode_application(annotation.annotation, &annotation.arguments, span)
}

/// An application holds its arguments by parameter, in declaration order: the ones it wrote, and
/// the empty array of a `vararg` it did not write, as kotlinc's constructor call does.
fn encode_application(
    class: TypeName,
    arguments: &[(String, AnnotationValue)],
    span: Span,
) -> Result<AnnotationIr, String> {
    let arguments = arguments
        .iter()
        .map(|(name, value)| {
            let value = encode_value(value, span).map_err(|refusal| {
                format!(
                    "{refusal} in the value of `{name}` of the annotation `{}`",
                    class.render()
                )
            })?;
            Ok(AnnotationArgumentIr {
                name: name.clone(),
                value,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(AnnotationIr {
        class: class_name(class),
        arguments,
    })
}

fn encode_value(value: &AnnotationValue, span: Span) -> Result<AnnotationValueIr, String> {
    let constant = |constant| Ok::<_, String>(AnnotationValueKind::Constant(constant));
    let kind = match value {
        AnnotationValue::Boolean(value) => constant(Constant::Boolean(*value)),
        AnnotationValue::Byte(value) => constant(Constant::Byte(*value)),
        AnnotationValue::Short(value) => constant(Constant::Short(*value)),
        AnnotationValue::Int(value) => constant(Constant::Int(*value)),
        AnnotationValue::Long(value) => constant(Constant::Long(*value)),
        AnnotationValue::UByte(value) => constant(Constant::UByte(*value)),
        AnnotationValue::UShort(value) => constant(Constant::UShort(*value)),
        AnnotationValue::UInt(value) => constant(Constant::UInt(*value)),
        AnnotationValue::ULong(value) => constant(Constant::ULong(*value)),
        AnnotationValue::Char(value) => constant(Constant::Char(*value)),
        AnnotationValue::Float(value) => constant(Constant::FloatBits(value.to_bits())),
        AnnotationValue::Double(value) => constant(Constant::DoubleBits(value.to_bits())),
        AnnotationValue::String(value) => constant(Constant::String(
            value.as_str().ok_or("an unpaired surrogate")?.to_string(),
        )),
        AnnotationValue::Enum(class, entry) => Ok(AnnotationValueKind::EnumEntry {
            class: class_name(*class),
            entry: entry.clone(),
        }),
        AnnotationValue::Class(ty) => {
            identity(*ty, TypeParameters::NONE).map(AnnotationValueKind::Class)
        }
        AnnotationValue::Annotation {
            internal, values, ..
        } => encode_application(*internal, values, span).map(AnnotationValueKind::Annotation),
        AnnotationValue::Array(elements) => elements
            .iter()
            .map(|element| encode_value(element, span))
            .collect::<Result<_, _>>()
            .map(AnnotationValueKind::Array),
    }?;
    Ok(AnnotationValueIr { span, kind })
}
