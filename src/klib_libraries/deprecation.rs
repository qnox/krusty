//! Deprecation of klib declarations, published at the provider boundary: the level in effect under
//! this compilation's API version, with the declaration's diagnostic rendering.

use super::classifier_signatures::LoadedClassifier;
use super::external_identities::ExternalIdentities;
use crate::libraries::declaration_rendering::{
    classifier_symbol, constructor_deprecation, constructor_symbol, publish_property, published,
    ClassifierShape, FunctionSymbol, PropertyDeclaration,
};
use crate::libraries::{FunctionInfo, LibraryMember, LibraryType, PropertyInfo};
use crate::metadata::semantic::{
    declared_deprecation, AnnotationApplication, KotlinConstructor, KotlinFunction, KotlinProperty,
};
use crate::types::{Deprecation, TypeName};

fn effective(
    identities: &ExternalIdentities,
    applications: &[AnnotationApplication],
) -> Option<Deprecation> {
    declared_deprecation(applications)?.effective(identities.api_version())
}

pub(super) fn publish_function(
    identities: &ExternalIdentities,
    declaration: &KotlinFunction,
    function: &mut FunctionInfo,
) {
    let Some(deprecation) = effective(identities, &declaration.annotation_applications) else {
        return;
    };
    let symbol = FunctionSymbol {
        name: &function.callable.name,
        generic_sig: function.generic_sig.as_ref(),
        receiver: function.receiver,
        params: &function.callable.params,
        ret: function.callable.ret,
        call_sig: &function.call_sig,
        context_count: function.context_count,
        suspend: function.flags.suspend,
        java_static: false,
    }
    .render();
    function.callable.deprecation = Some(published(deprecation, symbol));
}

pub(super) fn publish_property_accessors(
    identities: &ExternalIdentities,
    declaration: &KotlinProperty,
    property: &mut PropertyInfo,
) {
    publish_property(
        property,
        effective(identities, &declaration.annotation_applications),
        effective(
            identities,
            &declaration.getter_modifiers.annotation_applications,
        ),
        effective(
            identities,
            &declaration.setter_modifiers.annotation_applications,
        ),
        PropertyDeclaration::Kotlin,
    );
}

/// The facts of a loaded class that its rendering and its constructors' name.
fn shape_of(identity: TypeName, loaded: &LoadedClassifier) -> ClassifierShape<'_> {
    let shape = &loaded.shape;
    ClassifierShape {
        name: identity,
        kind: shape.kind,
        is_fun_interface: shape.is_fun_interface(),
        is_companion: loaded.is_companion,
        type_parameters: &shape.type_parameters.type_params,
        type_parameter_bounds: &shape.type_parameters.type_param_bounds,
        type_parameter_variances: &shape.type_parameters.type_param_variances,
        supertypes: &shape.supertype_templates,
    }
}

fn effective_classifier(
    identities: &ExternalIdentities,
    loaded: &LoadedClassifier,
) -> Option<Deprecation> {
    loaded
        .deprecation
        .as_deref()?
        .effective(identities.api_version())
}

pub(super) fn publish_classifier(
    identities: &ExternalIdentities,
    identity: TypeName,
    loaded: &LoadedClassifier,
    record: &mut LibraryType,
) {
    let Some(deprecation) = effective_classifier(identities, loaded) else {
        return;
    };
    let symbol = classifier_symbol(&shape_of(identity, loaded));
    record.deprecation = Some(published(deprecation, symbol));
}

/// A constructor reports its own deprecation or its classifier's, rendered as the constructor.
pub(super) fn publish_constructor(
    identities: &ExternalIdentities,
    identity: TypeName,
    loaded: &LoadedClassifier,
    declaration: &KotlinConstructor,
    constructor: &mut LibraryMember,
) {
    let Some(deprecation) = constructor_deprecation(
        effective(identities, &declaration.annotation_applications),
        effective_classifier(identities, loaded),
    ) else {
        return;
    };
    let symbol = constructor_symbol(
        constructor,
        &shape_of(identity, loaded),
        loaded.shape.outer_instance,
    );
    constructor.deprecation = Some(published(deprecation, symbol));
}
