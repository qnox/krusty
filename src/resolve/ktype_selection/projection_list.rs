//! Selects the stdlib constructor a read of `KType.arguments` builds its result with.
//!
//! A target that stores a type's arguments as variance codes and types (Native's static `typeOf`
//! object) answers `KType.arguments` with the stdlib's own
//! `kotlin.native.internal.KTypeProjectionList(IntArray, Array<KType?>)`, which builds each
//! `KTypeProjection` from those two arrays. The constructor is found by its exact signature, once
//! per compilation, and both the checker and the dependency prewalk read this one selection.

use crate::ir::IrRuntimeConstruction;
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::{type_name, Ty};

/// The one constructor of `kotlin.native.internal.KTypeProjectionList` taking exactly an `IntArray`
/// and an `Array<KType?>`, or `None` when the platform declares no single one.
pub(crate) fn selected(source: &dyn SymbolSource) -> Option<IrRuntimeConstruction> {
    let (namespace, name) =
        SymbolNamespace::classifier_key(type_name("kotlin/native/internal/KTypeProjectionList"));
    let record = source.classifier_symbols(namespace, name);
    let (classifier_name, classifier) = (record.classifier_name?, record.classifier.clone()?);
    let variances = Ty::obj("kotlin/IntArray");
    let types = Ty::array(Ty::nullable(Ty::obj("kotlin/reflect/KType")));
    let mut matching = classifier
        .constructors
        .iter()
        .filter(|constructor| constructor.params.as_slice() == [variances, types]);
    let (Some(constructor), None) = (matching.next(), matching.next()) else {
        return None;
    };
    Some(IrRuntimeConstruction {
        classifier: classifier_name,
        constructor: constructor.external_identity?,
        parameters: constructor.params.clone(),
    })
}
