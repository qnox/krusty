//! Defaults that construct an annotation, closed over the annotation class they call.
//!
//! A parameter whose default is `Ann(…)` serializes as a constructor call. The call names only the
//! members it writes; the member types and the declaration defaults of the members it omits belong
//! to the annotation class, which another library may declare. The default closes where that class
//! is published, into the same [`DefaultValue::Annotation`] a module annotation's default is.

use super::classifier_records::published_constructor;
use super::external_identities::ExternalIdentities;
use super::inventory::PackageInventory;
use super::parameter_defaults::{AnnotationConstruction, ConstructionArgument, DeclaredDefaults};
use crate::libraries::{AnnotationArgumentProvenance, DefaultValue};

/// The defaults `declared` publishes: its constants, and for a parameter whose default constructs an
/// annotation, that annotation closed over its class. A construction the class cannot close stays
/// unpublished, so a call that omits the argument is rejected rather than miscompiled.
pub(super) fn published_defaults(
    inventory: &PackageInventory,
    identities: &ExternalIdentities,
    declared: &DeclaredDefaults,
) -> Vec<Option<DefaultValue>> {
    let mut values = declared.get();
    let constructions = declared.annotation_constructions();
    if constructions.is_empty() {
        return values;
    }
    values.resize(constructions.len(), None);
    for (value, construction) in values.iter_mut().zip(&constructions) {
        if value.is_none() {
            *value = construction
                .as_ref()
                .and_then(|construction| close(inventory, identities, construction));
        }
    }
    values
}

fn close(
    inventory: &PackageInventory,
    identities: &ExternalIdentities,
    construction: &AnnotationConstruction,
) -> Option<DefaultValue> {
    let (classifier, loaded, constructor) =
        inventory.sole_constructor(&construction.constructor)?;
    if !loaded.shape.is_annotation() || constructor.declaration.vararg.is_some() {
        return None;
    }
    let published = published_constructor(inventory, identities, classifier, loaded, constructor);
    let names = &constructor.declaration.param_names;
    if names.len() != published.params.len() {
        return None;
    }
    let mut supplied: Vec<Option<DefaultValue>> = vec![None; names.len()];

    for (ordinal, argument) in &construction.arguments {
        let parameter = *published.params.get(*ordinal)?;
        let value = match argument {
            ConstructionArgument::Constant(value) => {
                value.fills_param_ty(parameter).then(|| value.clone())?
            }
            ConstructionArgument::Annotation(nested) => {
                let nested = close(inventory, identities, nested)?;
                let DefaultValue::Annotation {
                    classifier: nested_classifier,
                    ..
                } = &nested
                else {
                    return None;
                };
                (parameter.kotlin_class_internal() == Some(*nested_classifier)).then_some(nested)?
            }
        };
        *supplied.get_mut(*ordinal)? = Some(value);
    }
    let omitted = (0..names.len())
        .filter(|ordinal| supplied[*ordinal].is_none())
        .map(|ordinal| u32::try_from(ordinal).ok())
        .collect::<Option<Vec<_>>>()?;
    // An omitted member takes the annotation class's own default, which it must declare.
    let mut defaults = published.default_values.clone();
    defaults.resize(names.len(), None);
    let values = supplied
        .into_iter()
        .zip(&defaults)
        .map(|(supplied, declared)| supplied.or_else(|| declared.clone()))
        .collect::<Option<Vec<_>>>()?;
    Some(DefaultValue::Annotation {
        classifier,
        // A library annotation has no declaration in this module.
        constructor: None,
        members: names.iter().cloned().zip(published.params).collect(),
        values,
        defaults,
        // The IR lists arguments by member ordinal, so the order they were written in is unknown.
        arguments: AnnotationArgumentProvenance::checked(names.len(), None, omitted)?,
    })
}
