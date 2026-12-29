//! A module property as kotlinc's IR keeps it: a backing field with its initializer, under the
//! default accessors.

use super::function::{plugin_span, BodyEncoder, BodyScope};
use super::Refusal;
use crate::ast::PropDecl;
use crate::diag::Span;
use crate::fir::{DeclarationId, FirStatementKind};
use krusty_plugin_api::ir::{ExpressionKind, PropertyIr, Visibility};

/// The property `declaration` whose initializer is the checked body in `scope`.
pub(super) fn encode_property(
    scope: BodyScope<'_, '_>,
    declaration: DeclarationId,
) -> Result<PropertyIr, Refusal> {
    let observed = scope.observed;
    let index = observed.index;
    let name = index
        .declaration_name(declaration)
        .unwrap_or("")
        .to_string();
    let refuse = |span: Span, what: String| Refusal {
        source: observed.source,
        span,
        what,
    };
    let Some(syntax) = observed.declarations.property(observed.file, declaration) else {
        return Err(refuse(Span::new(0, 0), format!("the property `{name}`")));
    };
    if let Some(what) = property_shape(syntax) {
        return Err(refuse(syntax.span, format!("{what} of `{name}`")));
    }
    if scope.has_type_annotation(syntax.declaration_span) {
        return Err(refuse(
            syntax.span,
            format!("an annotated type in `{name}`"),
        ));
    }
    let visibility = match index
        .declaration_header(declaration)
        .map(|header| header.visibility)
    {
        Some(crate::types::Visibility::Public) => Visibility::Public,
        Some(crate::types::Visibility::Internal) => Visibility::Internal,
        Some(crate::types::Visibility::Private) => Visibility::Private,
        Some(crate::types::Visibility::Protected) if scope.owner_is_class => Visibility::Protected,
        other => {
            return Err(refuse(
                syntax.span,
                format!("the visibility {other:?} of `{name}`"),
            ))
        }
    };
    let Some(signature) = index.signature(declaration) else {
        return Err(refuse(syntax.span, format!("the type of `{name}`")));
    };
    let [root] = observed.body.roots() else {
        return Err(refuse(syntax.span, format!("the initializer of `{name}`")));
    };
    let Some(FirStatementKind::Expression(value)) = observed
        .body
        .statement(*root)
        .map(|statement| &statement.kind)
    else {
        return Err(refuse(syntax.span, format!("the initializer of `{name}`")));
    };
    let offsets = scope.offsets;
    // kotlinc starts a property at `val` or `var`, past its modifiers, and ends its default
    // accessors where the written type ends, or the name without one.
    let written_type = syntax.ty.as_ref().map(|ty| {
        let spans = &observed.file.written_type_spans;
        spans.get(&ty.span).copied().unwrap_or(ty.span)
    });
    let accessors_end = written_type.unwrap_or(syntax.name_span).hi;
    let start = syntax.span.lo;
    let mut encoder = BodyEncoder::for_initializer(scope);
    let ty = encoder.ty(signature.result.get(), syntax.span)?;
    let mut initializer = encoder.expression(*value)?;
    // kotlinc evaluates a `const val`'s initializer before any plugin sees it.
    if syntax.is_const {
        let constant = index
            .compile_time_constant(declaration)
            .ok_or_else(|| refuse(syntax.span, format!("the value of `{name}`")))?;
        initializer.kind = ExpressionKind::Constant(encoder.constant(
            &crate::fir::library_constant_value(constant),
            signature.result.get(),
            syntax.span,
        )?);
    }
    let span = plugin_span(offsets, Span::new(start, syntax.span.hi));
    let written_annotations = index.declaration_applied_annotations(declaration);
    if written_annotations.len() != syntax.annotations.len() {
        return Err(refuse(
            syntax.span,
            format!("an annotation of `{name}` the compiler did not keep"),
        ));
    }
    super::annotations::refuse_setter_parameter(written_annotations)
        .map_err(|what| refuse(syntax.span, what))?;
    let annotations = super::annotations::encode_property_annotations(index, declaration, span)
        .map_err(|what| refuse(syntax.span, what))?;
    Ok(PropertyIr {
        annotations: annotations.property,
        field_annotations: annotations.field,
        getter_annotations: annotations.getter,
        setter_annotations: annotations.setter,
        span,
        accessors: plugin_span(offsets, Span::new(start, accessors_end)),
        name,
        visibility,
        mutable: syntax.is_var,
        constant: syntax.is_const,
        ty,
        initializer,
    })
}

/// What `property` has that [`PropertyIr`] does not carry.
fn property_shape(property: &PropDecl) -> Option<&'static str> {
    if property.receiver.is_some() || !property.context_params.is_empty() {
        Some("the receivers")
    } else if !property.type_params.is_empty() {
        Some("the type parameters")
    } else if property.delegate.is_some() {
        Some("the delegate")
    } else if property.getter_declared || property.getter.is_some() || property.setter.is_some() {
        Some("the written accessors")
    } else if property.explicit_backing_field.is_some() {
        Some("the explicit backing field")
    } else if property.is_lateinit
        || property.is_external
        || property.is_expect
        || property.is_actual
        || property.is_abstract
        || property.is_open
        || property.is_override
        || property.is_companion_extension
        || property.is_companion_block_member
    {
        Some("the modifiers")
    } else if property.init.is_none() {
        Some("the missing initializer")
    } else {
        None
    }
}
