//! Selects the stdlib declarations a target that lowers `typeOf<T>()` the way kotlinc-wasm and
//! kotlinc-native do builds a `KType` with: the internal `KTypeImpl(classifier, arguments,
//! isMarkedNullable)`, the public `KTypeProjection(variance, type)`, and the `kotlin.collections`
//! function making the arguments list. Each is found by its exact signature, once per
//! compilation; a library that lacks one has no selection and the target declines `typeOf`.

use super::for_loop_iteration::RuntimeConstruction;
use crate::fir::ExternalCallableId;
use crate::libraries::FnKind;
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::{type_name, Ty};

/// The declarations a lowered `typeOf` calls.
#[derive(Clone, Debug)]
pub struct KTypeConstruction {
    /// `KTypeImpl(KClassifier?, List<KTypeProjection>, Boolean)`.
    pub ktype: RuntimeConstruction,
    /// `KTypeProjection(KVariance?, KType?)`.
    pub projection: RuntimeConstruction,
    /// `kotlin.collections.emptyList<T>()`.
    pub empty_list: ExternalCallableId,
    /// `kotlin.collections.listOf<T>(element: T)`.
    pub single_list: ExternalCallableId,
    /// `kotlin.collections.listOf<T>(vararg elements: T)`.
    pub list: ExternalCallableId,
}

pub(crate) fn selected(source: &dyn SymbolSource) -> Option<KTypeConstruction> {
    let projection_ty = Ty::obj("kotlin/reflect/KTypeProjection");
    let ktype_ty = Ty::obj("kotlin/reflect/KType");
    let projections = Ty::obj_args("kotlin/collections/List", &[projection_ty]);
    let classifier = Ty::nullable(Ty::obj("kotlin/reflect/KClassifier"));
    let variance = Ty::nullable(Ty::obj("kotlin/reflect/KVariance"));
    let ktype = constructor(
        source,
        "kotlin/reflect/KTypeImpl",
        &[classifier, projections, Ty::Boolean],
    )?;
    let projection = constructor(
        source,
        "kotlin/reflect/KTypeProjection",
        &[variance, Ty::nullable(ktype_ty)],
    )?;
    Some(KTypeConstruction {
        ktype,
        projection,
        empty_list: list_function(source, "emptyList", |params| params.is_empty())?,
        single_list: list_function(
            source,
            "listOf",
            |params| matches!(params, [parameter] if parameter.is_ty_param()),
        )?,
        list: list_function(source, "listOf", |params| {
            matches!(params, [parameter] if !parameter.is_ty_param()
                && parameter.non_null().array_elem().is_some())
        })?,
    })
}

/// The one constructor of `class` taking exactly `parameters`.
fn constructor(
    source: &dyn SymbolSource,
    class: &str,
    parameters: &[Ty],
) -> Option<RuntimeConstruction> {
    let (namespace, name) = SymbolNamespace::classifier_key(type_name(class));
    let record = source.classifier_symbols(namespace, name);
    let (classifier_name, classifier) = (record.classifier_name?, record.classifier.clone()?);
    let mut matching = classifier
        .constructors
        .iter()
        .filter(|constructor| constructor.params.as_slice() == parameters);
    let (Some(constructor), None) = (matching.next(), matching.next()) else {
        return None;
    };
    Some(RuntimeConstruction {
        classifier: classifier_name,
        constructor: constructor.external_identity?,
        parameters: constructor.params.clone().into_boxed_slice(),
    })
}

/// The one top-level function `name` of `kotlin.collections` without a receiver whose parameters
/// satisfy `shape`.
fn list_function(
    source: &dyn SymbolSource,
    name: &str,
    shape: impl Fn(&[Ty]) -> bool,
) -> Option<ExternalCallableId> {
    let symbols = source.symbols(
        SymbolNamespace::Package(type_name("kotlin/collections")),
        name,
    );
    let mut matching = symbols.callables.functions().iter().filter(|function| {
        function.kind == FnKind::TopLevel
            && function.semantic_receiver().is_none()
            && function.context_count == 0
            && shape(&function.semantic_params())
    });
    let (Some(function), None) = (matching.next(), matching.next()) else {
        return None;
    };
    function.callable.external_identity
}
