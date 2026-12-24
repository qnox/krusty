//! An `expect` classifier's type-parameter list and supertypes, rendered from resolved identities.
//!
//! An `expect` the report names is excluded from signature resolution, so its header has no
//! resolved record. What it declares is still bound: each classifier a written type names was
//! bound by the ordinary scope tower before actualization ran, so the renderer reads identities
//! and never interprets a spelling. A name no classifier was bound to is a type parameter (or an
//! unresolved reference, which has its own error) and renders as written.

use super::*;

/// The `<out T : Bound, U>` list and the supertypes of one classifier, as the reference compiler
/// renders them.
#[derive(Clone, Debug, Default)]
pub struct RenderedClassifierHeader {
    /// The whole `<…>` list, or empty when the classifier declares no type parameters.
    pub formals: String,
    /// The declared supertypes, superclass first. Empty when none were written.
    pub supertypes: Vec<String>,
}

pub(super) fn render(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    classifier: DeclarationId,
) -> Option<RenderedClassifierHeader> {
    let source = headers.declarations.anchor(classifier)?.source;
    let HeaderDeclarationKind::Classifier {
        type_parameters,
        bounds,
        supertypes,
        base,
        ..
    } = headers.syntax.declaration(classifier)?.kind
    else {
        return None;
    };
    let bounds = headers.syntax.bounds(bounds);
    let formals = headers
        .syntax
        .type_parameters(type_parameters)
        .iter()
        .map(|parameter| {
            let name = headers.lookup_names.get(parameter.name)?;
            let variance = if parameter.flags.is_in() {
                "in "
            } else if parameter.flags.is_out() {
                "out "
            } else {
                ""
            };
            let declared = bounds
                .iter()
                .filter(|bound| bound.parameter == parameter.name)
                .map(|bound| render_type(headers, bindings, source, bound.ty))
                .collect::<Option<Vec<_>>>()?;
            Some(if declared.is_empty() {
                format!("{variance}{name}")
            } else {
                format!("{variance}{name} : {}", declared.join(", "))
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let supertypes = base
        .into_iter()
        .chain(headers.syntax.type_operands(supertypes).iter().copied())
        .map(|supertype| render_type(headers, bindings, source, supertype))
        .collect::<Option<Vec<_>>>()?;
    Some(RenderedClassifierHeader {
        formals: if formals.is_empty() {
            String::new()
        } else {
            format!("<{}>", formals.join(", "))
        },
        supertypes,
    })
}

fn render_type(
    headers: &StreamedHeaderModule,
    bindings: &ActualizationTypeBindings,
    source: SourceFileId,
    id: HeaderTypeId,
) -> Option<String> {
    let ty = headers.syntax.ty(id)?;
    if ty.flags.star_projection() {
        return Some("*".to_string());
    }
    let mut rendered = match ty.kind {
        HeaderTypeKind::Classifier { detail, .. } => {
            let detail = headers.syntax.classifier_type(detail)?;
            let name = match bindings.type_classifier(source, id) {
                Some(classifier) => crate::types::Ty::obj_name(classifier).source_name(),
                None => headers
                    .syntax
                    .type_path(detail.path)
                    .iter()
                    .map(|segment| headers.lookup_names.get(*segment))
                    .collect::<Option<Vec<_>>>()?
                    .join("."),
            };
            let arguments = headers
                .syntax
                .type_operands(detail.arguments)
                .iter()
                .map(|argument| render_type(headers, bindings, source, *argument))
                .collect::<Option<Vec<_>>>()?;
            if arguments.is_empty() {
                name
            } else {
                format!("{name}<{}>", arguments.join(", "))
            }
        }
        HeaderTypeKind::Function {
            parameters, result, ..
        } => {
            let mut operands = headers
                .syntax
                .type_operands(parameters)
                .iter()
                .map(|operand| render_type(headers, bindings, source, *operand))
                .collect::<Option<Vec<_>>>()?;
            let receiver = if ty.flags.function_receiver() && !operands.is_empty() {
                format!("{}.", operands.remove(0))
            } else {
                String::new()
            };
            let result = match result {
                Some(result) => render_type(headers, bindings, source, result)?,
                None => "Unit".to_string(),
            };
            format!(
                "{}{receiver}({}) -> {result}",
                if ty.flags.suspend_function() {
                    "suspend "
                } else {
                    ""
                },
                operands.join(", ")
            )
        }
    };
    if ty.flags.in_projection() {
        rendered = format!("in {rendered}");
    }
    if ty.flags.out_projection() {
        rendered = format!("out {rendered}");
    }
    if ty.flags.nullable() {
        rendered.push('?');
    }
    Some(rendered)
}
