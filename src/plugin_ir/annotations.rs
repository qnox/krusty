//! The annotations of a declaration: each names its class and the arguments the application wrote,
//! which the host makes the call of the annotation class's one constructor, as kotlinc's IR has it.
//! That is the same for a Kotlin and a Java annotation class.

use krusty_plugin_api::ir::{
    AnnotationArgumentIr, AnnotationIr, Constant, ExpressionIr, ExpressionKind, Span,
};

use crate::fir::{DeclarationId, PropertyAccessor, ResolvedModuleIndex};
use crate::plugin_types::class_name;
use crate::types::{AnnotationValue, PropertyAnnotationSite, ResolvedAnnotation};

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
    let class = annotation.annotation;
    let what = |what: &str| format!("{what} of the annotation `{}`", class.render());
    let written = annotation
        .written
        .as_ref()
        .ok_or_else(|| what("the written form"))?;
    // kotlinc's call holds them by parameter, so they go in declaration order.
    let mut positions = written.order.to_vec();
    positions.sort_unstable();
    let arguments = positions
        .into_iter()
        .map(|position| {
            let (name, value) = annotation
                .arguments
                .get(usize::from(position))
                .ok_or_else(|| what("an argument"))?;
            let value = constant(value).ok_or_else(|| what(&format!("the value of `{name}`")))?;
            Ok(AnnotationArgumentIr {
                name: name.clone(),
                value: ExpressionIr {
                    span,
                    kind: ExpressionKind::Constant(value),
                },
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(AnnotationIr {
        class: class_name(class),
        arguments,
    })
}

/// A primitive or string argument; an enum entry, a class, an array and a nested annotation are
/// not covered.
fn constant(value: &AnnotationValue) -> Option<Constant> {
    Some(match value {
        AnnotationValue::Boolean(value) => Constant::Boolean(*value),
        AnnotationValue::Byte(value) => Constant::Byte(*value),
        AnnotationValue::Short(value) => Constant::Short(*value),
        AnnotationValue::Int(value) => Constant::Int(*value),
        AnnotationValue::Long(value) => Constant::Long(*value),
        AnnotationValue::Char(value) => Constant::Char(*value),
        AnnotationValue::Float(value) => Constant::FloatBits(value.to_bits()),
        AnnotationValue::Double(value) => Constant::DoubleBits(value.to_bits()),
        AnnotationValue::String(value) => Constant::String(value.as_str()?.to_string()),
        AnnotationValue::UByte(_)
        | AnnotationValue::UShort(_)
        | AnnotationValue::UInt(_)
        | AnnotationValue::ULong(_)
        | AnnotationValue::Enum(..)
        | AnnotationValue::Class(_)
        | AnnotationValue::Annotation { .. }
        | AnnotationValue::Array(_) => return None,
    })
}
