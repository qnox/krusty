//! A module property as kotlinc's IR keeps it: a backing field with its initializer, under the
//! default accessors.

use super::function::{
    member_modality, plugin_span, type_annotation, BodyEncoder, BodyScope, OwnerClass,
    WrittenModality,
};
use super::{Refusal, SourceFileId};
use crate::ast::{File, PropDecl};
use crate::diag::kotlinc_offsets::Utf16Offsets;
use crate::diag::Span;
use crate::fir::{DeclarationId, FirStatementKind, ResolvedModuleIndex};
use crate::plugin_types::{identity, TypeParameters};
use krusty_plugin_api::ir::{ClassKind, ExpressionKind, PropertyIr, Visibility};

/// What a property's declaration says, without its initializer.
pub(super) struct PropertyDeclaration<'a> {
    pub(super) index: &'a ResolvedModuleIndex,
    pub(super) file: &'a File,
    pub(super) source: SourceFileId,
    pub(super) offsets: &'a Utf16Offsets,
    pub(super) declaration: DeclarationId,
    pub(super) syntax: &'a PropDecl,
    pub(super) owner_class: Option<OwnerClass>,
}

/// The property `declaration` whose initializer is the checked body in `scope`.
pub(super) fn encode_property(
    scope: BodyScope<'_, '_>,
    declaration: DeclarationId,
    owner_class: Option<OwnerClass>,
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
    let mut property = encode_declared_property(PropertyDeclaration {
        index,
        file: observed.file,
        source: observed.source,
        offsets: scope.offsets,
        declaration,
        syntax,
        owner_class,
    })?;
    let (Some(signature), [root]) = (index.signature(declaration), observed.body.roots()) else {
        return Err(refuse(syntax.span, format!("the initializer of `{name}`")));
    };
    let Some(FirStatementKind::Expression(value)) = observed
        .body
        .statement(*root)
        .map(|statement| &statement.kind)
    else {
        return Err(refuse(syntax.span, format!("the initializer of `{name}`")));
    };
    let mut encoder = BodyEncoder::for_initializer(scope);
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
    property.initializer = Some(initializer);
    Ok(property)
}

/// The property `declaration` writes, with no initializer.
pub(super) fn encode_declared_property(
    property: PropertyDeclaration<'_>,
) -> Result<PropertyIr, Refusal> {
    let PropertyDeclaration {
        index,
        file,
        source,
        offsets,
        declaration,
        syntax,
        owner_class,
    } = property;
    let name = index
        .declaration_name(declaration)
        .unwrap_or("")
        .to_string();
    let refuse = |span: Span, what: String| Refusal { source, span, what };
    let bodiless = syntax.init.is_none();
    let may_be_bodiless =
        syntax.is_abstract || owner_class.is_some_and(|owner| owner.kind == ClassKind::Interface);
    if let Some(what) = property_shape(syntax) {
        return Err(refuse(syntax.span, format!("{what} of `{name}`")));
    }
    if bodiless && !may_be_bodiless {
        return Err(refuse(
            syntax.span,
            format!("the missing initializer of `{name}`"),
        ));
    }
    if type_annotation(file, syntax.declaration_span).is_some() {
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
        Some(crate::types::Visibility::Protected) if owner_class.is_some() => Visibility::Protected,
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
    // kotlinc starts a property at `val` or `var`, past its modifiers, and ends its default
    // accessors where the written type ends, or the name without one.
    let written_type = syntax.ty.as_ref().map(|ty| {
        let spans = &file.written_type_spans;
        spans.get(&ty.span).copied().unwrap_or(ty.span)
    });
    let accessors_end = written_type.unwrap_or(syntax.name_span).hi;
    let start = syntax.span.lo;
    let ty = identity(signature.result.get(), TypeParameters::NONE)
        .map_err(|what| refuse(syntax.span, what))?;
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
        modality: member_modality(
            owner_class,
            visibility,
            &WrittenModality {
                bodiless,
                is_abstract: syntax.is_abstract,
                is_open: syntax.is_open,
                is_override: syntax.is_override,
                is_final: syntax.is_final,
            },
        ),
        mutable: syntax.is_var,
        constant: syntax.is_const,
        ty,
        initializer: None,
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
        || property.is_companion_extension
        || property.is_companion_block_member
    {
        Some("the modifiers")
    } else {
        None
    }
}
