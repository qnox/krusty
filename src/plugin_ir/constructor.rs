//! A primary constructor as kotlinc's IR keeps it, with the property each `val` or `var` parameter
//! declares: its initializer is the parameter.

use super::function::{member_modality, plugin_span, BodyScope, OwnerClass, WrittenModality};
use super::Refusal;
use crate::ast::{ClassDecl, DeclId, PropParam};
use crate::diag::Span;
use crate::fir::DeclarationId;
use crate::types::Visibility as SourceVisibility;
use krusty_plugin_api::ir::{
    ConstructorIr, ExpressionIr, ExpressionKind, ParameterIr, PropertyIr, ValueId, Visibility,
};

/// A primary constructor and its `val`/`var` parameters' properties, in parameter order.
pub(super) struct PrimaryConstructor {
    pub(super) constructor: ConstructorIr,
    pub(super) properties: Vec<(DeclarationId, PropertyIr)>,
}

/// The primary constructor of `class`, whose checked body `scope` observes. `class_span` is where
/// kotlinc places the one a class does not declare.
pub(super) fn encode_primary_constructor(
    scope: BodyScope<'_, '_>,
    declaration: DeclId,
    class: &ClassDecl,
    class_span: krusty_plugin_api::ir::Span,
    owner_class: OwnerClass,
) -> Result<PrimaryConstructor, Refusal> {
    let observed = scope.observed;
    let index = observed.index;
    let name = &class.name;
    let refuse = |span: Span, what: String| Refusal {
        source: observed.source,
        span,
        what,
    };
    let parameters = observed.body.parameters();
    if parameters.len() != class.props.len() {
        return Err(refuse(
            class.span,
            format!("the primary constructor parameters of `{name}`"),
        ));
    }
    let declared_visibility = if class.singleton {
        SourceVisibility::Private
    } else {
        class.primary_ctor_modifiers.visibility
    };
    let span = class
        .primary_constructor_signature_span
        .map_or(class_span, |span| plugin_span(scope.offsets, span));
    let callable = DeclarationId::from_raw(observed.owner.raw());
    let written = class.primary_ctor_annotations.as_ref().map_or(0, Vec::len);
    let annotations = super::annotations::encode_annotations(index, callable, written, span)
        .map_err(|what| refuse(class.span, what))?;
    let mut constructor = ConstructorIr {
        span,
        annotations,
        visibility: visibility(declared_visibility).ok_or_else(|| {
            refuse(
                class.span,
                format!("the primary constructor visibility of `{name}`"),
            )
        })?,
        parameters: Vec::with_capacity(parameters.len()),
    };
    let mut properties = Vec::new();
    for (ordinal, (parameter, written)) in parameters.iter().zip(&class.props).enumerate() {
        if let Some(what) = parameter_shape(written) {
            return Err(refuse(
                written.span,
                format!("{what} of the parameter `{}` of `{name}`", written.name),
            ));
        }
        if scope.has_type_annotation(written.declaration_span) {
            return Err(refuse(
                written.span,
                format!("an annotated type in `{}`", written.name),
            ));
        }
        let ty = crate::plugin_types::identity(
            parameter.ty.get(),
            crate::plugin_types::TypeParameters::NONE,
        )
        .map_err(|what| refuse(written.span, what))?;
        // kotlinc starts a parameter that declares a property, and that property, at `val` or
        // `var`, past the modifiers; the property's initializer keeps them. Any other parameter
        // is its whole declaration.
        let start = if written.is_property {
            written.binding_start
        } else {
            written.declaration_span.lo
        };
        let span = plugin_span(scope.offsets, Span::new(start, written.declaration_span.hi));
        let property = written
            .is_property
            .then(|| {
                observed
                    .declarations
                    .constructor_property_declaration(declaration, ordinal as u32)
                    .ok_or_else(|| refuse(written.span, format!("the property `{}`", written.name)))
            })
            .transpose()?;
        let annotations = match property {
            Some(property) => super::annotations::encode_property_parameter_annotations(
                index,
                callable,
                ordinal as u32,
                property,
                written.annotations.len(),
                span,
            ),
            None => super::annotations::encode_parameter_annotations(
                index,
                callable,
                ordinal as u32,
                written.annotations.len(),
                span,
            ),
        }
        .map_err(|what| refuse(written.span, what))?;
        constructor.parameters.push(ParameterIr {
            span,
            annotations,
            name: written.name.clone(),
            ty: ty.clone(),
        });
        let Some(property) = property else {
            continue;
        };
        let declared = index
            .declaration_header(property)
            .map(|header| header.visibility);
        let property_visibility = declared.and_then(visibility).ok_or_else(|| {
            refuse(
                written.span,
                format!("the visibility {declared:?} of `{}`", written.name),
            )
        })?;
        let annotations = super::annotations::encode_property_annotations(index, property, span)
            .map_err(|what| refuse(written.span, what))?;
        properties.push((
            property,
            PropertyIr {
                annotations: annotations.property,
                field_annotations: annotations.field,
                getter_annotations: annotations.getter,
                setter_annotations: annotations.setter,
                span,
                accessors: span,
                name: written.name.clone(),
                visibility: property_visibility,
                modality: member_modality(
                    Some(owner_class),
                    property_visibility,
                    &WrittenModality {
                        bodiless: false,
                        is_abstract: false,
                        is_open: written.is_open,
                        is_override: written.is_override,
                        is_final: written.is_final,
                    },
                ),
                mutable: written.is_var,
                constant: false,
                ty,
                initializer: Some(ExpressionIr {
                    span: plugin_span(scope.offsets, written.declaration_span),
                    // Slot 0 is the class's `this`; the constructor's parameters follow it.
                    kind: ExpressionKind::GetInitializerParameter(ValueId(ordinal as u32 + 1)),
                }),
            },
        ));
    }
    Ok(PrimaryConstructor {
        constructor,
        properties,
    })
}

fn visibility(visibility: SourceVisibility) -> Option<Visibility> {
    match visibility {
        SourceVisibility::Public => Some(Visibility::Public),
        SourceVisibility::Internal => Some(Visibility::Internal),
        SourceVisibility::Private => Some(Visibility::Private),
        SourceVisibility::Protected => Some(Visibility::Protected),
        _ => None,
    }
}

/// What `parameter` has that neither [`ParameterIr`] nor [`PropertyIr`] carries.
fn parameter_shape(parameter: &PropParam) -> Option<&'static str> {
    if parameter.is_vararg {
        Some("the `vararg` modifier")
    } else if parameter.default.is_some() {
        Some("the default value")
    } else if parameter.is_actual {
        Some("the modifiers")
    } else {
        None
    }
}
