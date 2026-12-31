//! A target-neutral dependency provider over decoded KLIB metadata.
//!
//! Native and Wasm both read their libraries from KLIBs. This provider publishes those
//! declarations through the same [`SymbolSource`] boundary as every other provider, normalized into
//! the common library model, and tags each one with the exact public `IdSignature` that joins a
//! selected declaration to its serialized IR body. Nothing here names a target.
//!
//! Declarations are validated and loaded once, when the provider is built. Conversion into
//! selection candidates is lazy and memoized per lookup key. [`KlibDeclarationBodies`] answers the
//! other half of that join: the decoded IR body serialized under a published signature.

mod annotation_construction_defaults;
mod archives;
mod builtin_realizations;
mod classifier_records;
mod classifier_signatures;
mod collection_roles;
mod compiled_entries;
mod declaration_bodies;
#[cfg(test)]
pub(crate) use declaration_bodies::tests::parameter_default_errors::malformed_override;
mod declaration_signatures;
mod direct_c_calls;
mod external_identities;
mod inventory;
mod lookup;
pub(crate) mod parameter_defaults;
mod platform;
mod resident_budget;
mod runtime_exception_layouts;
mod serialized_references;
mod shared_archive_indexes;
mod shared_libraries;
mod shared_trees;
mod struct_members;
mod target_intrinsics;
#[cfg(test)]
pub(crate) mod tests;

use crate::language_version::LanguageVersion;
use crate::metadata::semantic::KotlinPackage;
use crate::symbol_source::{SymbolNamespace, SymbolSource};
use crate::types::TypeName;

pub use archives::OpenedKlibLibraries;
pub use archives::{KlibLibrariesOpenError, KlibLibraryInput, KlibStdlibSemantics};
pub(crate) use declaration_bodies::FileLocalFunctionKind;
pub(crate) use declaration_bodies::{
    member_signature, EmittedBody, EmittedRootsReach, EmittedTypeArgument, KlibCalleeOrigin,
    LocatedClass, LocatedMember, LocatedStaticField, DEFAULT_PROPERTY_ACCESSOR,
};
pub use declaration_bodies::{
    KlibBodyLibrary, KlibDeclarationBodies, KlibDeclarationBodiesError, KlibSignatureLink,
};
pub use declaration_signatures::KlibLibraryError;
pub use serialized_references::{
    KlibReferenceBinding, KlibReferenceBindings, KlibReferenceDispatch, KlibReferenceOrigin,
};
pub(crate) use target_intrinsics::{
    ir_string_annotation, is_native_memory_access_ir, is_runtime_entry_ir, names_annotation,
    runtime_entry_symbol, runtime_export_symbol, wasm_import,
};
pub use target_intrinsics::{KlibIntrinsicCallable, KlibIntrinsicFacts};

/// Declarations of a set of KLIB libraries, published as one symbol source.
///
/// The loaded declarations are immutable and shared, as are the identities, lookups and
/// declaration memos derived from them at one API level; each compilation walks its own body
/// graph. [`KlibLibraries::for_compilation`] starts another compilation over the same
/// declarations without decoding or loading them again.
/// What every compilation over one input set shares: declarations, bodies and reference bindings,
/// all read-only once built.
#[derive(Clone)]
pub(crate) struct SharedKlibParts {
    inventory: std::sync::Arc<inventory::PackageInventory>,
    bodies: std::sync::Arc<KlibDeclarationBodies>,
    inline_bodies: std::sync::Arc<KlibDeclarationBodies>,
    references: std::sync::Arc<KlibReferenceBindings>,
    body_snapshot: Option<crate::libraries::DependencyBodySnapshot>,
    per_api_table: PerApiTable,
}

/// What compilations over one library set derive from it at one API level and share. Each value
/// is a function of the declarations and the level alone, whichever compilation asked first.
#[derive(Default)]
pub(crate) struct PerApi {
    identities: external_identities::ExternalIdentities,
    lookups: lookup::SymbolLookups,
    memos: crate::symbol_source::ProviderMemos,
}

type PerApiTable = std::sync::Arc<
    std::sync::Mutex<crate::fx_hash::HashMap<LanguageVersion, std::sync::Arc<PerApi>>>,
>;

fn per_api(table: &PerApiTable, api: LanguageVersion) -> std::sync::Arc<PerApi> {
    let mut table = table.lock().unwrap_or_else(|p| p.into_inner());
    table
        .entry(api)
        .or_insert_with(|| {
            let mut per = PerApi::default();
            per.identities.set_api_version(api);
            std::sync::Arc::new(per)
        })
        .clone()
}

pub struct KlibLibraries {
    inventory: std::sync::Arc<inventory::PackageInventory>,
    bodies: std::sync::Arc<KlibDeclarationBodies>,
    /// The prepared-inline copies, the exclusive source of an inline function's cross-module body.
    inline_bodies: std::sync::Arc<KlibDeclarationBodies>,
    references: std::sync::Arc<KlibReferenceBindings>,
    body_snapshot: Option<crate::libraries::DependencyBodySnapshot>,
    per: std::sync::Arc<PerApi>,
    per_api_table: PerApiTable,
    /// The checked body graph this compilation's consumers extend. It is never shared: its facts
    /// are everything walked so far, so one kept longer would hand a program the facts that only
    /// another program's roots reach.
    body_graph: crate::symbol_source::SharedCompilationState,
    /// The declarations under this compilation's function type kinds. The lookups below it are
    /// shared between compilations and keep the annotations.
    function_kinds: crate::libraries::function_kinds::FunctionKindView,
    /// `-api-version` for this compilation. It withholds `@SinceKotlin` properties newer than
    /// this level. The loaded inventory stays shared; each compilation's identities carry the level
    /// its own lookups publish against.
    api_version: LanguageVersion,
    /// The `@ExportForCppRuntime` symbols the target's C runtime references: the names it defines
    /// weakly so that a program supplying the symbol overrides them. A library function exported
    /// under one is called by the runtime although no Kotlin body calls it. Empty for a target
    /// without a C runtime.
    runtime_exports: std::sync::Arc<crate::fx_hash::HashSet<String>>,
}

impl KlibLibraries {
    /// The declaration a linked dependency names, realized once per compilation by
    /// `SymbolLookups::dependency_callable`.
    fn realize_dependency_callable(
        &self,
        linked: &crate::libraries::KlibDependencyCallable,
    ) -> Option<(
        crate::fir::ExternalCallableId,
        crate::libraries::ExternalCallableRealization,
    )> {
        let bound = self.bound_dependency(linked);
        // A file-private intrinsic is published under the public identity its metadata declares.
        let identity = self
            .inventory
            .intrinsic_facts()
            .file_private_public_identity(&bound)
            .unwrap_or(&bound);
        // A serialized identity names one declaration: a function, a property accessor or a
        // constructor.
        let external =
            if let Some((placement, loaded)) = self.inventory.dependency_function(identity) {
                let package = crate::libraries::EnclosingBounds::default();
                let enclosing = self
                    .inventory
                    .dependency_declaring_class(identity)
                    .map_or(&package, |(_, class)| class.type_parameters.enclosing());
                lookup::published_function(
                    &self.inventory,
                    &self.per.identities,
                    loaded,
                    placement,
                    enclosing,
                )
                .callable
                .external_identity?
            } else if let Some((placement, loaded, classifier)) =
                self.inventory.dependency_property(identity)
            {
                let package = crate::libraries::EnclosingBounds::default();
                let enclosing = classifier.map_or(&package, |classifier| {
                    classifier.type_parameters.enclosing()
                });
                let property =
                    lookup::published_property(&self.per.identities, loaded, placement, enclosing);
                // The accessor the identity serializes; the realization check below proves it.
                let setter = loaded.setter.as_ref().is_some_and(|setter| {
                    identity.declaration
                        == crate::libraries::KlibDeclarationSignature::Accessor(setter.clone())
                });
                if setter {
                    property.setter?.external_identity?
                } else {
                    property.getter.external_identity?
                }
            } else if let Some((owner, classifier, constructor)) =
                self.inventory.dependency_constructor(identity)
            {
                classifier_records::published_constructor(
                    &self.inventory,
                    &self.per.identities,
                    owner,
                    classifier,
                    constructor,
                )
                .external_identity?
            } else {
                // An enum class's implicit `values`, `valueOf` or `entries` getter, normalized
                // exactly as the class publishes it.
                let (owner, classifier) = self.inventory.dependency_enum_member(identity)?;
                classifier_records::enum_class_members(&self.per.identities, owner, classifier)
                    .into_iter()
                    .filter_map(|(_, member)| member.external_identity)
                    .find(|&external| {
                        self.external_callable(external).is_some_and(|realization| {
                            realization.dependency_callable.as_ref() == Some(linked)
                        })
                    })?
            };
        let realization = self.external_callable(external)?;
        (realization.dependency_callable.as_ref() == Some(linked))
            .then_some((external, realization))
    }

    /// The identity the inventory holds for the declaration the program links `linked` to: the
    /// declaration of the same signature in the library the checker bound it to, which is the one
    /// class the inventory keeps for the name.
    pub(crate) fn bound_dependency(
        &self,
        linked: &crate::libraries::KlibDependencyCallable,
    ) -> crate::libraries::KlibDependencyCallable {
        if self.inventory.declares_dependency(linked) {
            return linked.clone();
        }
        self.bodies
            .module_names()
            .map(|module| crate::libraries::KlibDependencyCallable {
                module: module.to_owned(),
                declaration: linked.declaration.clone(),
            })
            .find(|bound| {
                self.inventory.declares_dependency(bound)
                    && self.bodies.linked(bound.clone()) == *linked
            })
            .unwrap_or_else(|| linked.clone())
    }

    /// Build the provider from decoded package fragments, each paired with its package's exact
    /// segments. Fragments of one package, from one library or several, are merged. Every
    /// declaration is loaded here; a declaration that cannot be loaded rejects the whole set.
    pub fn from_packages(
        packages: Vec<(Vec<String>, KotlinPackage)>,
    ) -> Result<Self, KlibLibraryError> {
        Ok(Self::over(std::sync::Arc::new(
            inventory::PackageInventory::from_packages(
                packages
                    .into_iter()
                    .map(|(segments, package)| (segments, package, false))
                    .collect(),
            )?,
        )))
    }

    /// Build one named in-memory KLIB provider. Test and compiler-owned synthetic libraries use
    /// this when their callable identities must join serialized bodies exactly as an archive's
    /// manifest `unique_name` would.
    #[cfg(test)]
    pub(crate) fn from_named_packages(
        module: &str,
        packages: Vec<(Vec<String>, KotlinPackage)>,
    ) -> Result<Self, KlibLibraryError> {
        Ok(Self::over(std::sync::Arc::new(
            inventory::PackageInventory::from_package_inputs(
                packages
                    .into_iter()
                    .map(|(segments, package)| {
                        (segments, package, false, false, Some(module.to_owned()))
                    })
                    .collect(),
            )?,
        )))
    }

    /// The part of this provider that every compilation over the same inputs shares.
    fn into_shared(self) -> SharedKlibParts {
        SharedKlibParts {
            inventory: self.inventory,
            bodies: self.bodies,
            inline_bodies: self.inline_bodies,
            references: self.references,
            body_snapshot: self.body_snapshot,
            per_api_table: self.per_api_table,
        }
    }

    /// A provider over shared declarations for one compilation, with no selected identities yet.
    fn from_shared(parts: &SharedKlibParts) -> Self {
        Self {
            inventory: std::sync::Arc::clone(&parts.inventory),
            bodies: std::sync::Arc::clone(&parts.bodies),
            inline_bodies: std::sync::Arc::clone(&parts.inline_bodies),
            references: std::sync::Arc::clone(&parts.references),
            body_snapshot: parts.body_snapshot.clone(),
            per: per_api(&parts.per_api_table, LanguageVersion::default()),
            body_graph: Default::default(),
            function_kinds: Default::default(),
            per_api_table: std::sync::Arc::clone(&parts.per_api_table),
            api_version: LanguageVersion::default(),
            runtime_exports: Default::default(),
        }
    }

    /// The same declarations, for another compilation with no selected identities yet.
    pub fn for_compilation(&self) -> Self {
        Self {
            inventory: std::sync::Arc::clone(&self.inventory),
            bodies: std::sync::Arc::clone(&self.bodies),
            inline_bodies: std::sync::Arc::clone(&self.inline_bodies),
            references: std::sync::Arc::clone(&self.references),
            body_snapshot: self.body_snapshot.clone(),
            per: std::sync::Arc::clone(&self.per),
            body_graph: Default::default(),
            function_kinds: Default::default(),
            per_api_table: std::sync::Arc::clone(&self.per_api_table),
            api_version: self.api_version,
            runtime_exports: std::sync::Arc::clone(&self.runtime_exports),
        }
    }

    /// The same declarations, with a derived state of their own: the external identities, symbol
    /// lookups and provider memos that compilations share start empty, and nothing a compilation
    /// of `self` derived is visible to compilations of the result. What those compilations emit
    /// must not depend on which of them ran first, which is what this lets a test pin.
    pub fn with_isolated_derived_state(&self) -> Self {
        let table = PerApiTable::default();
        Self {
            per: per_api(&table, self.api_version),
            per_api_table: table,
            ..self.for_compilation()
        }
    }

    /// Select which `@SinceKotlin` properties this compilation may call.
    pub fn with_api_version(mut self, api_version: LanguageVersion) -> Self {
        self.api_version = api_version;
        self.per = per_api(&self.per_api_table, api_version);
        self.body_graph = Default::default();
        self
    }

    /// Name the symbols the target's C runtime references (see `runtime_exports`), so the
    /// library functions exported under them are roots of the program.
    pub fn with_runtime_exports(mut self, symbols: crate::fx_hash::HashSet<String>) -> Self {
        self.runtime_exports = std::sync::Arc::new(symbols);
        self
    }

    fn over(inventory: std::sync::Arc<inventory::PackageInventory>) -> Self {
        Self::over_with_bodies(inventory, KlibDeclarationBodies::default())
    }

    fn over_with_bodies(
        inventory: std::sync::Arc<inventory::PackageInventory>,
        bodies: KlibDeclarationBodies,
    ) -> Self {
        Self::over_with_bodies_and_snapshot(
            inventory,
            bodies,
            std::sync::Arc::new(KlibDeclarationBodies::default()),
            None,
        )
    }

    fn over_with_bodies_and_snapshot(
        inventory: std::sync::Arc<inventory::PackageInventory>,
        bodies: KlibDeclarationBodies,
        inline_bodies: std::sync::Arc<KlibDeclarationBodies>,
        body_snapshot: Option<crate::libraries::DependencyBodySnapshot>,
    ) -> Self {
        let table = PerApiTable::default();
        let mut libraries = Self {
            inventory,
            bodies: std::sync::Arc::new(bodies),
            inline_bodies,
            references: std::sync::Arc::default(),
            body_snapshot,
            per: per_api(&table, LanguageVersion::default()),
            body_graph: Default::default(),
            function_kinds: Default::default(),
            per_api_table: std::sync::Arc::clone(&table),
            api_version: LanguageVersion::default(),
            runtime_exports: Default::default(),
        };
        let opened = std::sync::Arc::new(Self {
            inventory: std::sync::Arc::clone(&libraries.inventory),
            bodies: std::sync::Arc::clone(&libraries.bodies),
            inline_bodies: std::sync::Arc::clone(&libraries.inline_bodies),
            runtime_exports: Default::default(),
            references: std::sync::Arc::default(),
            body_snapshot: None,
            per: per_api(&table, LanguageVersion::default()),
            body_graph: Default::default(),
            function_kinds: Default::default(),
            per_api_table: std::sync::Arc::clone(&table),
            api_version: LanguageVersion::default(),
        });
        libraries.references = std::sync::Arc::new(KlibReferenceBindings::over(opened));
        libraries
    }

    /// Intrinsic declarations authenticated from the compilation-selected target stdlib.
    pub fn intrinsic_facts(&self) -> &KlibIntrinsicFacts {
        self.inventory.intrinsic_facts()
    }

    /// Exact serialized bodies indexed from the same compilation inputs as the declarations.
    pub fn declaration_bodies(&self) -> &KlibDeclarationBodies {
        &self.bodies
    }

    /// The prepared-inline copies of the inline functions the same inputs declare.
    pub fn inline_declaration_bodies(&self) -> &KlibDeclarationBodies {
        &self.inline_bodies
    }

    /// Frozen serialized-reference bindings from the same archive generation as the bodies.
    pub fn reference_bindings(&self) -> &KlibReferenceBindings {
        &self.references
    }

    pub fn dependency_body_snapshot(&self) -> Option<&crate::libraries::DependencyBodySnapshot> {
        self.body_snapshot.as_ref()
    }
}

impl SymbolSource for KlibLibraries {
    fn declaration_walk_memo(&self) -> Option<&crate::symbol_source::ProviderMemoSlot> {
        Some(&self.per.memos.declaration_walks)
    }

    fn builtin_implementation_memo(
        &self,
    ) -> Option<&crate::symbol_source::BuiltinImplementationMemo> {
        Some(
            &self
                .function_kinds
                .memos(&self.per.memos)
                .builtin_implementations,
        )
    }

    fn hierarchy_member_memo(&self) -> Option<&crate::symbol_source::HierarchyMemberMemo> {
        Some(&self.function_kinds.memos(&self.per.memos).hierarchy_members)
    }

    fn checked_klib_body_graph(&self) -> Option<&crate::symbol_source::SharedCompilationState> {
        Some(&self.body_graph)
    }

    fn bind_klib_body_references(&self, identity: &crate::libraries::KlibDependencyCallable) {
        for bodies in [&self.bodies, &self.inline_bodies] {
            if let Some((arena, _)) = bodies.function(identity) {
                self.references.bind_tree(&identity.module, arena);
            }
        }
    }

    fn classifier_declaration_name(
        &self,
        declaration: crate::libraries::ClassifierDeclarationKey,
    ) -> Option<Option<crate::types::ClassifierDeclarationName>> {
        use crate::libraries::ClassifierDeclarationKey as Key;
        match declaration {
            Key::TypeAlias(identity) => self
                .inventory
                .type_alias(identity)
                .map(|alias| alias.declaration_name.as_deref().cloned()),
            Key::Ordinary(identity) => {
                if let Some(record) = self.inventory.classifier(identity) {
                    return Some(record.shape.declaration_name.clone());
                }
                let function = crate::libraries::function_classifiers::classifier(identity)
                    .filter(|function| function.identity() == identity)?;
                Some(
                    crate::libraries::function_classifiers::synthetic(function)
                        .declaration_name
                        .clone(),
                )
            }
        }
    }

    fn package_exists(&self, parent: TypeName, name: &str) -> bool {
        self.inventory.package_exists(parent, name)
    }

    fn symbols(
        &self,
        namespace: SymbolNamespace,
        name: &str,
    ) -> std::sync::Arc<crate::libraries::ResolvedSymbols> {
        self.function_kinds.symbols(namespace, name, || {
            self.per.lookups.symbols(namespace, name, || {
                lookup::declared_symbols(&self.inventory, &self.per.identities, namespace, name)
            })
        })
    }

    fn klib_body_class_contract(
        &self,
        classifier: crate::types::TypeName,
    ) -> Option<crate::libraries::KlibBodyClassContract> {
        let mut contract = self.inventory.class_body_contract(classifier)?;
        // The checker bound the class its module sees; the program's link decides which
        // library's declaration of it every body reads.
        contract.module = self
            .bodies
            .linked_class_module(&contract.module, &contract.signature);
        Some(contract)
    }

    fn publishes_klib_class(&self, classifier: crate::types::TypeName) -> bool {
        self.inventory.class_body_contract(classifier).is_some()
    }

    fn external_callable(
        &self,
        identity: crate::fir::ExternalCallableId,
    ) -> Option<crate::libraries::ExternalCallableRealization> {
        let mut realization = self.per.identities.realization(identity)?;
        let Some(bound) = realization.dependency_callable.as_ref() else {
            return Some(realization);
        };
        let linked = self.bodies.linked(bound.clone());
        // The class and its callable signatures link independently. The selected callable's
        // header must be authenticated against the class that serializes it.
        if let Some((owner, class)) = self.inventory.dependency_declaring_class(bound) {
            let mut contract = class.body_contract(owner, linked.module.clone());
            contract.struct_type = self.inventory.struct_type(class);
            contract.struct_layout = self.inventory.struct_layout(class);
            realization.klib_body_class_contract = Some(contract);
        }
        realization.dependency_callable = Some(linked);
        Some(realization)
    }

    fn external_callable_by_dependency(
        &self,
        linked: &crate::libraries::KlibDependencyCallable,
    ) -> Option<(
        crate::fir::ExternalCallableId,
        crate::libraries::ExternalCallableRealization,
    )> {
        self.per
            .lookups
            .dependency_callable(linked, || self.realize_dependency_callable(linked))
    }

    fn runtime_export_roots(&self) -> Vec<crate::libraries::KlibDependencyCallable> {
        self.bodies.runtime_exports(&self.runtime_exports)
    }

    fn klib_overridden_callables(
        &self,
        identity: &crate::libraries::KlibDependencyCallable,
    ) -> Vec<crate::libraries::KlibDependencyCallable> {
        self.bodies
            .overridden_callables(identity)
            .into_iter()
            .map(|overridden| self.bodies.linked(overridden))
            .collect()
    }

    fn is_platform_stdlib_dependency(
        &self,
        identity: &crate::libraries::KlibDependencyCallable,
    ) -> bool {
        let declared = match &identity.declaration {
            crate::libraries::KlibDeclarationSignature::Accessor(_) => self
                .inventory
                .dependency_property(identity)
                .is_some_and(|(_, property, _)| property.compiler_builtin_owner),
            _ => match self.inventory.dependency_function(identity) {
                Some((_, function)) => function.compiler_builtin_owner,
                // A constructor belongs to the stdlib exactly when its declaring class does.
                None => self
                    .inventory
                    .dependency_constructor(identity)
                    .is_some_and(|(_, classifier, _)| classifier.compiler_builtin_owner),
            },
        };
        declared
            || self
                .inventory
                .dependency_enum_member(identity)
                .is_some_and(|(_, classifier)| classifier.compiler_builtin_owner)
    }

    fn external_property(
        &self,
        identity: crate::fir::ExternalPropertyId,
    ) -> Option<crate::libraries::ExternalPropertyRealization> {
        self.per.identities.property(identity)
    }
}
