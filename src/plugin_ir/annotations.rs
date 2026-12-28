//! The annotations of a declaration: each names its class and the arguments the application wrote,
//! which the host makes the call of the annotation class's one constructor, as kotlinc's IR has it.
//! That is the same for a Kotlin and a Java annotation class.

use krusty_plugin_api::ir::{
    AnnotationArgumentIr, AnnotationIr, Constant, ExpressionIr, ExpressionKind, Span,
};

use super::types::class_name;
use crate::fir::{DeclarationId, ResolvedModuleIndex};
use crate::types::{AnnotationValue, ResolvedAnnotation};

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

fn encode_applied(
    applied: &[ResolvedAnnotation],
    written: usize,
    span: Span,
) -> Result<Vec<AnnotationIr>, String> {
    if applied.len() != written {
        return Err("an annotation the compiler did not keep".into());
    }
    applied
        .iter()
        .map(|annotation| encode_annotation(annotation, span))
        .collect()
}

fn encode_annotation(annotation: &ResolvedAnnotation, span: Span) -> Result<AnnotationIr, String> {
    let class = annotation.annotation;
    let what = |what: &str| format!("{what} of the annotation `{}`", class.render());
    let written = annotation
        .written
        .as_ref()
        .ok_or_else(|| what("the written form"))?;
    if written.use_site.is_some() {
        return Err(what("the use-site target"));
    }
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
