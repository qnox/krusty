//! Constructor declaration identities, annotations, and effective visibilities collected for a
//! class signature.

use super::*;
use crate::fir::{DeclarationId, StreamedHeaderModule};

pub(super) struct ClassConstructorMetadata {
    pub(super) primary_declaration: Option<DeclarationId>,
    pub(super) secondary_declarations: Vec<Option<DeclarationId>>,
    pub(super) primary_annotations: Vec<TypeName>,
    pub(super) secondary_annotations: Vec<Vec<TypeName>>,
    pub(super) primary_implicit: bool,
    pub(super) primary_visibility: Visibility,
    pub(super) secondary_visibilities: Vec<Visibility>,
}

/// Computes the effective primary constructor visibility, preserving Kotlin's implicit defaults
/// (`private` for enum classes, `protected` for sealed classes) when no modifier is written.
pub(super) fn primary_constructor_visibility(class: &ClassDecl) -> Visibility {
    if class.is_enum() && class.primary_ctor_modifiers.visibility_span.is_none() {
        Visibility::Private
    } else if class.is_sealed() && class.primary_ctor_modifiers.visibility_span.is_none() {
        Visibility::Protected
    } else {
        class.primary_ctor_modifiers.visibility
    }
}

/// Computes effective visibilities for each secondary constructor, preserving Kotlin's implicit
/// defaults (`private` for enum classes, `protected` for sealed classes) when unwritten.
pub(super) fn secondary_constructor_visibilities(class: &ClassDecl) -> Vec<Visibility> {
    class
        .secondary_ctors
        .iter()
        .map(|constructor| {
            if class.is_enum() && !constructor.visibility_written {
                Visibility::Private
            } else if class.is_sealed() && !constructor.visibility_written {
                Visibility::Protected
            } else {
                constructor.visibility
            }
        })
        .collect()
}

/// Collects constructor declaration ids, resolved annotation identities, and effective
/// visibilities for `class`.
pub(super) fn collect_class_constructor_metadata(
    class: &ClassDecl,
    file_index: u32,
    compact_headers: Option<&StreamedHeaderModule>,
    compact_classifier_id: Option<DeclarationId>,
    table: &SymbolTable,
) -> ClassConstructorMetadata {
    let primary_declaration = compact_headers
        .and_then(|headers| streamed_constructor_declaration(headers, compact_classifier_id?, 0));
    let secondary_declarations: Vec<Option<DeclarationId>> = class
        .secondary_ctors
        .iter()
        .enumerate()
        .map(|(index, _)| {
            compact_headers.and_then(|headers| {
                streamed_constructor_declaration(
                    headers,
                    compact_classifier_id?,
                    u32::try_from(index + 1).expect("too many secondary constructors"),
                )
            })
        })
        .collect();
    let primary_annotations = match (compact_headers, primary_declaration) {
        (Some(headers), Some(declaration)) => streamed_resolved_declaration_annotations(
            headers,
            declaration,
            &table.resolved_annotations,
        ),
        _ => class
            .primary_ctor_annotations
            .iter()
            .flatten()
            .filter_map(|annotation| table.resolved_annotation(file_index, annotation))
            .collect(),
    };
    let secondary_annotations = match compact_headers {
        Some(headers) => secondary_declarations
            .iter()
            .map(|declaration| {
                compact_declaration_annotation_identities(
                    headers,
                    *declaration,
                    &table.resolved_annotations,
                )
            })
            .collect(),
        None => class
            .secondary_ctors
            .iter()
            .map(|constructor| {
                constructor
                    .annotations
                    .iter()
                    .filter_map(|annotation| table.resolved_annotation(file_index, annotation))
                    .collect::<Vec<_>>()
            })
            .collect(),
    };
    let primary_implicit = class.primary_ctor_annotations.is_some()
        && class.primary_constructor_signature_span.is_none();
    ClassConstructorMetadata {
        primary_declaration,
        secondary_declarations,
        primary_annotations,
        secondary_annotations,
        primary_implicit,
        primary_visibility: primary_constructor_visibility(class),
        secondary_visibilities: secondary_constructor_visibilities(class),
    }
}
