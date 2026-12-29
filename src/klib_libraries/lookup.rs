//! Memoized `(namespace, name)` lookups over the loaded inventory.

use crate::fx_hash::HashMap;

use super::builtin_realizations;
use super::classifier_records::{associated_callables, classifier_record};
use super::declaration_signatures::{LoadedFunction, LoadedProperty};
use super::external_identities::ExternalIdentities;
use super::inventory::PackageInventory;
use crate::fir::ExternalCallableId;
use crate::libraries::{
    declared_function, declared_property, function_classifiers, CallablePlacement, Callables,
    ClassifierDeclaration, ExternalCallableKind, ExternalCallableRealization, FnKind, FunctionInfo,
    FunctionSet, KlibDependencyCallable, PropertyAccessorNames, PropertyInfo, PropertySet,
    ResolvedSymbols,
};
use crate::symbol_source::SymbolNamespace;
use crate::types::TypeName;
use crate::worker_cells::SharedCell;

/// The records of one namespace, by declaration name.
type NamespaceRecords = HashMap<Box<str>, std::sync::Arc<ResolvedSymbols>>;

/// One immutable record per lookup key. A record is built at most once, so every lookup of a key
/// returns the same candidates carrying the same identities.
#[derive(Default)]
pub(super) struct SymbolLookups {
    records: SharedCell<HashMap<SymbolNamespace, NamespaceRecords>>,
    dependency_callables: SharedCell<HashMap<KlibDependencyCallable, DependencyCallable>>,
}

/// The identity and realization a linked dependency declaration resolves to, if it resolves.
type DependencyCallable = Option<(ExternalCallableId, ExternalCallableRealization)>;

impl SymbolLookups {
    /// The declaration `linked` names, realized at most once: every walk, support unit and inline
    /// template that reaches the same dependency reads the first realization.
    pub(super) fn dependency_callable(
        &self,
        linked: &KlibDependencyCallable,
        realize: impl FnOnce() -> DependencyCallable,
    ) -> DependencyCallable {
        if let Some(known) = self.dependency_callables.borrow().get(linked) {
            return known.clone();
        }
        let realized = realize();
        self.dependency_callables
            .borrow_mut()
            .insert(linked.clone(), realized.clone());
        realized
    }

    pub(super) fn symbols(
        &self,
        namespace: SymbolNamespace,
        name: &str,
        build: impl FnOnce() -> ResolvedSymbols,
    ) -> std::sync::Arc<ResolvedSymbols> {
        if let Some(record) = self
            .records
            .borrow()
            .get(&namespace)
            .and_then(|records| records.get(name))
        {
            return std::sync::Arc::clone(record);
        }
        let record = std::sync::Arc::new(build());
        self.records
            .borrow_mut()
            .entry(namespace)
            .or_default()
            .insert(name.into(), std::sync::Arc::clone(&record));
        record
    }
}

/// The declarations at one key, normalized into selection candidates: the classifier the
/// namespace declares under `name`, and the callables it declares under `name`. A package
/// declares its top-level functions and properties; a classifier declares the callables named
/// through it with no value operand.
pub(super) fn declared_symbols(
    inventory: &PackageInventory,
    identities: &ExternalIdentities,
    namespace: SymbolNamespace,
    name: &str,
) -> ResolvedSymbols {
    // A probe never interns its leaf: only an already-interned identity can name a published
    // classifier, and a package interns its declarations' identities when it is loaded.
    if let SymbolNamespace::Package(package) = namespace {
        inventory.load_package(package);
    }
    let declared_identity = namespace.existing_classifier(name);
    let alias = declared_identity.and_then(|identity| inventory.type_alias(identity));
    let declared = declared_identity.filter(|identity| inventory.classifier(*identity).is_some());
    let (classifier_name, classifier, classifier_declaration) = match (alias, declared) {
        (Some(alias), _) => {
            let classifier = classifier_record(inventory, identities, alias.target)
                .map(std::sync::Arc::new)
                .or_else(|| {
                    function_classifiers::classifier(alias.target)
                        .map(|function| language_function_record(identities, function))
                });
            (
                Some(alias.target),
                classifier,
                Some(ClassifierDeclaration::TypeAlias(alias.clone())),
            )
        }
        (None, Some(identity)) => (
            Some(identity),
            classifier_record(inventory, identities, identity).map(std::sync::Arc::new),
            Some(ClassifierDeclaration::Ordinary(identity)),
        ),
        // `FunctionN`, `SuspendFunctionN` and `KFunctionN` are declared by the language, not by
        // any library: no KLIB serializes them.
        (None, None) => match language_function_classifier(namespace, name) {
            Some(function) => (
                Some(function.identity()),
                Some(language_function_record(identities, function)),
                Some(ClassifierDeclaration::Ordinary(function.identity())),
            ),
            None => (None, None, None),
        },
    };
    let (overloads, properties) = match namespace {
        SymbolNamespace::Package(package) => (
            inventory
                .functions(package, name)
                .map(|loaded| {
                    published_function(
                        inventory,
                        identities,
                        loaded,
                        CallablePlacement::Package(package),
                        &Default::default(),
                    )
                })
                .filter(is_source_candidate)
                .collect(),
            inventory
                .properties(package, name)
                .map(|loaded| {
                    published_property(
                        identities,
                        loaded,
                        CallablePlacement::Package(package),
                        &Default::default(),
                    )
                })
                .collect(),
        ),
        SymbolNamespace::Classifier(owner) => {
            associated_callables(inventory, identities, owner, name)
        }
    };
    let companion_extensions = match namespace {
        SymbolNamespace::Package(package) => {
            package_companion_extensions(inventory, identities, package, name)
        }
        SymbolNamespace::Classifier(_) => Callables::None,
    };
    ResolvedSymbols {
        classifier_name,
        classifier_declaration,
        classifier,
        builtin_classifier: false,
        callables: Callables::from_parts(
            FunctionSet { overloads },
            PropertySet {
                overloads: properties,
            },
        ),
        companion_extensions,
        importable_declaration: false,
    }
}

/// Whether a package's function is a candidate for a source reference. A HIDDEN one is none, as
/// kotlinc drops it: a library's own bodies reach it by its identity, not by name. A HIDDEN member
/// stays in its class's record, whose override edges need it, and selection skips it there.
fn is_source_candidate(function: &FunctionInfo) -> bool {
    !function.flags.deprecated_hidden
}

/// The written `companion fun/val C.name` declarations `package` declares under `name`, each a
/// receiver-less candidate named through its classifier.
fn package_companion_extensions(
    inventory: &PackageInventory,
    identities: &ExternalIdentities,
    package: TypeName,
    name: &str,
) -> Callables {
    let functions = inventory
        .companion_functions(package, name)
        .map(|(classifier, extension)| {
            published_function(
                inventory,
                identities,
                &extension.loaded,
                extension.placement(classifier),
                &Default::default(),
            )
        })
        .filter(is_source_candidate)
        .collect();
    let properties = inventory
        .companion_properties(package, name)
        .map(|(classifier, extension)| {
            published_property(
                identities,
                &extension.loaded,
                extension.placement(classifier),
                &Default::default(),
            )
        })
        .collect();
    Callables::from_parts(
        FunctionSet {
            overloads: functions,
        },
        PropertySet {
            overloads: properties,
        },
    )
}

/// The synthetic classifier record is the language's declaration source for its member `invoke`.
/// Publish the opaque callable identity on that same record so hierarchy lookup and override
/// planning observe it as the classifier's instance member.
fn language_function_record(
    identities: &ExternalIdentities,
    function: function_classifiers::FunctionClassifier,
) -> std::sync::Arc<crate::libraries::LibraryType> {
    let mut declaration = (*function_classifiers::synthetic(function)).clone();
    if !function.is_reflective() {
        if let Some(callables) = declaration.declared_callables.get_mut("invoke") {
            let (mut functions, properties) = std::mem::take(callables).into_parts();
            for invocation in &mut functions.overloads {
                if invocation.callable.semantic_role
                    == Some(crate::types::SemanticCallRole::KotlinFunctionInvoke)
                {
                    identities.assign_language_invoke(function.identity(), invocation);
                }
            }
            *callables = crate::libraries::Callables::from_parts(functions, properties);
        }
    }
    std::sync::Arc::new(declaration)
}

/// The shape a selected function or accessor at `placement` is realized as.
fn realization_kind(placement: CallablePlacement, extension: bool) -> ExternalCallableKind {
    match placement {
        CallablePlacement::Package(_) if extension => ExternalCallableKind::Extension,
        CallablePlacement::Package(_) | CallablePlacement::Associated { .. } => {
            ExternalCallableKind::TopLevel
        }
        // A member extension is still dispatched on an instance of its class.
        CallablePlacement::Member { .. } => ExternalCallableKind::Member,
    }
}

/// Normalize one loaded function at `placement` and give it its declaration's identity.
pub(super) fn published_function(
    inventory: &PackageInventory,
    identities: &ExternalIdentities,
    loaded: &LoadedFunction,
    placement: CallablePlacement,
    enclosing: &crate::libraries::EnclosingBounds,
) -> FunctionInfo {
    let mut function = declared_function(
        placement,
        &loaded.declaration,
        &loaded.parameters,
        &loaded.type_parameters,
        enclosing,
    );
    function.default_values = super::annotation_construction_defaults::published_defaults(
        inventory,
        identities,
        &loaded.defaults,
    );
    function.flags.deprecated_hidden = crate::metadata::semantic::declares_hidden_deprecation(
        &loaded.declaration.annotation_applications,
    );
    super::deprecation::publish_function(identities, &loaded.declaration, &mut function);
    // Over every logical parameter, context parameters first, as the callee's parameter index
    // counts them.
    let composable = crate::types::type_name(crate::libraries::COMPOSABLE_ANNOTATION);
    function.call_sig.composable_params = function
        .semantic_params()
        .iter()
        .map(|parameter| {
            matches!(
                parameter.non_null().kind(),
                crate::types::TyKind::Fun(signature)
                    if signature.type_annotations().any(|annotation| annotation == composable)
            )
        })
        .collect();
    // KLIB has no default-argument symbol: a declaration's defaults belong to its body, which the
    // declaring module's compilation realizes.
    function.callable.defaults_from_declaration =
        function.call_sig.param_defaults.as_slice().contains(&true);
    // A KLIB declaration's implementation is its serialized IR body unless provider normalization
    // authenticated an exact shared builtin or target-stdlib intrinsic declaration.
    match placement {
        CallablePlacement::Package(package) => builtin_realizations::realize_package_function(
            package,
            loaded.compiler_builtin_owner,
            &loaded.signature,
            &mut function,
        ),
        // Before the identity is assigned, so the realization every consumer of that identity
        // reads — a source call's and an expanded template's alike — carries the operation.
        CallablePlacement::Member { owner, .. } => {
            builtin_realizations::realize_member(
                owner,
                loaded.compiler_builtin_owner,
                &mut function,
            );
            crate::libraries::realize_class_is_instance(
                owner,
                loaded.compiler_builtin_owner,
                &mut function,
            );
        }
        CallablePlacement::Associated { .. } => {}
    }
    if let Some(intrinsic) = &loaded.target_intrinsic {
        function.callable.compiler_intrinsic = Some(intrinsic.operation);
        if matches!(placement, CallablePlacement::Member { .. }) {
            function.callable.member_realization =
                crate::libraries::MemberRealization::Intrinsic(intrinsic.operation);
        }
    }
    let kind = realization_kind(placement, function.kind == FnKind::Extension);
    identities.assign_function(loaded, kind, enclosing, &mut function);
    function
}

/// Normalize one loaded property at `placement` and give it and its accessors their
/// declarations' identities.
pub(super) fn published_property(
    identities: &ExternalIdentities,
    loaded: &LoadedProperty,
    placement: CallablePlacement,
    enclosing: &crate::libraries::EnclosingBounds,
) -> PropertyInfo {
    // Each accessor keeps the name its library declares it under.
    let accessors = PropertyAccessorNames {
        getter: loaded.getter.name(),
        setter: loaded.setter.as_ref().map(|setter| setter.name()),
    };
    let mut property = declared_property(
        placement,
        &loaded.declaration,
        &loaded.parameters,
        &loaded.type_parameters,
        accessors,
        enclosing,
    );
    // As for functions, the implementation is the serialized IR body of each accessor, unless
    // the property is a builtin.
    match placement {
        CallablePlacement::Package(package) => {
            builtin_realizations::realize_package_property(package, &mut property)
        }
        CallablePlacement::Member { owner, .. } => {
            builtin_realizations::realize_member_property(owner, &mut property)
        }
        CallablePlacement::Associated { .. } => {}
    }
    if let CallablePlacement::Member { owner, .. } = placement {
        builtin_realizations::realize_throwable_property(
            owner,
            loaded.compiler_builtin_owner,
            &mut property,
        );
        builtin_realizations::realize_result_failure_property(
            owner,
            loaded.compiler_builtin_owner,
            &mut property,
        );
        crate::libraries::realize_class_name_property(
            owner,
            loaded.compiler_builtin_owner,
            &mut property,
        );
    }
    property.deprecated_hidden = identities.api_version().withholds_declaration(
        loaded.declaration.deprecated_hidden,
        loaded.declaration.hidden_since,
        loaded.declaration.since_kotlin,
    );
    super::deprecation::publish_property_accessors(identities, &loaded.declaration, &mut property);
    let kind = realization_kind(placement, property.receiver.is_some());
    identities.assign_property(loaded, kind, enclosing, &mut property);
    property
}

fn language_function_classifier(
    namespace: SymbolNamespace,
    name: &str,
) -> Option<function_classifiers::FunctionClassifier> {
    let SymbolNamespace::Package(package) = namespace else {
        return None;
    };
    function_classifiers::classifier_name_in(package, name)
        .and_then(function_classifiers::classifier)
}
