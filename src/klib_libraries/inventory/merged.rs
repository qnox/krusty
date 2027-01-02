//! One package's declarations, merged from every fragment of that package in input order.
//!
//! Publication is decided within a package: a signature, a classifier identity and a type alias
//! identity each name their declaring package, so no declaration of another package can replace
//! or withdraw one of this package's.

use crate::fx_hash::{HashMap, HashSet};
use crate::metadata::id_signature::KlibAccessorIdSignature;
use std::sync::Arc;

use super::super::classifier_signatures::LoadedClassifier;
use super::super::declaration_signatures::{LoadedFunction, LoadedProperty};
use super::super::parameter_defaults::{DefaultSelection, ParameterDefaults};
use super::super::target_intrinsics::KlibIntrinsicFacts;
use super::dependency_identities::{
    DependencyIdentities, FunctionStore as PublishedFunction, PropertyStore, Store,
};
use super::loaded_packages::{package_identity, LoadedPackage};
use super::{companion_receiver, CompanionExtension};
use crate::libraries::AliasExpansion;
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::{KlibIrModuleTrees, KlibIrSignature};
use crate::types::TypeName;

/// Where inventory construction published each top-level function signature, so stdlib authority
/// is decided by lookup rather than by scanning every function published so far.
#[derive(Default)]
struct PublishedFunctions {
    /// Signatures the compilation-designated stdlib has published.
    authoritative: HashSet<KlibPublicIdSignature>,
    /// The stores holding at least one function with the signature; a store may repeat.
    stores: HashMap<KlibPublicIdSignature, Vec<FunctionStore>>,
}

impl PublishedFunctions {
    fn record(&mut self, function: &LoadedFunction, store: FunctionStore) {
        if function.compiler_builtin_owner {
            self.authoritative.insert(function.signature.clone());
        }
        self.stores
            .entry(function.signature.clone())
            .or_default()
            .push(store);
    }
}

/// One publication store of the inventory, keyed as the inventory keys it.
#[derive(Clone, Copy)]
enum FunctionStore {
    Package(TypeName),
    Companion(TypeName),
}

/// The loaded declarations of one package, keyed as the inventory keys them.
pub(super) struct MergedPackage {
    pub(super) functions: HashMap<TypeName, Vec<Arc<LoadedFunction>>>,
    pub(super) properties: HashMap<TypeName, Vec<Arc<LoadedProperty>>>,
    pub(super) classifiers: HashMap<TypeName, Arc<LoadedClassifier>>,
    /// The classes private to their class, or nested in one, which no source names: only an exact
    /// dependency identity finds a member of one.
    pub(super) hidden_classifiers: HashMap<TypeName, Arc<LoadedClassifier>>,
    pub(super) type_aliases: HashMap<TypeName, AliasExpansion>,
    /// Companion extensions by the classifier they are named through.
    pub(super) companion_functions: HashMap<TypeName, Vec<CompanionExtension<Arc<LoadedFunction>>>>,
    pub(super) companion_properties:
        HashMap<TypeName, Vec<CompanionExtension<Arc<LoadedProperty>>>>,
    /// The target intrinsics this package's metadata declares.
    pub(super) intrinsics: KlibIntrinsicFacts,
    /// Private top-level externals by declaring package. Kotlin/Native serializes an external
    /// under a public identity even when it is file-private, because the runtime implements it by
    /// name; a body of its own file calls it by that identity. It names nothing in its package.
    pub(super) private_externals: Vec<(TypeName, Arc<LoadedFunction>)>,
    /// The exact-identity index of the finished inventory, built on the first dependency lookup.
    pub(super) dependency_identities: std::sync::OnceLock<DependencyIdentities>,
}

impl MergedPackage {
    /// Merge loaded package fragments, in input order, into one inventory. Nothing is loaded here,
    /// so an archive's fragments loaded once serve every input set that includes the archive.
    pub(super) fn from_loaded_packages<'a>(
        packages: impl IntoIterator<Item = &'a LoadedPackage>,
    ) -> Self {
        let mut inventory = Self {
            functions: HashMap::default(),
            properties: HashMap::default(),
            classifiers: HashMap::default(),
            hidden_classifiers: HashMap::default(),
            type_aliases: HashMap::default(),
            companion_functions: HashMap::default(),
            companion_properties: HashMap::default(),
            intrinsics: KlibIntrinsicFacts::default(),
            private_externals: Vec::new(),
            dependency_identities: std::sync::OnceLock::new(),
        };
        // A type alias's qualified identity omits its declaring archive. When an ordinary
        // dependency and an exact friend both publish the same identity, keep the friend-owned
        // declaration just as classifier selection below does. Otherwise dependency ordering
        // could make an inaccessible alias shadow the declaration this compilation may use.
        let mut type_alias_friends = HashMap::default();
        let mut published_functions = PublishedFunctions::default();
        for package in packages {
            let identity = package_identity(&package.segments);
            let internal_friend = package.internal_friend;
            for expansion in &package.type_aliases {
                let selected = type_alias_friends
                    .get(&expansion.identity)
                    .is_none_or(|selected_friend| !selected_friend && internal_friend);
                if selected {
                    type_alias_friends.insert(expansion.identity, internal_friend);
                    inventory
                        .type_aliases
                        .insert(expansion.identity, expansion.clone());
                }
            }
            for loaded in &package.private_externals {
                if loaded.declaration.is_external {
                    inventory.intrinsics.insert(loaded);
                }
                inventory.private_externals.push((identity, loaded.clone()));
            }
            for entry in &package.functions {
                let function = &entry.function;
                inventory.intrinsics.insert(function);
                if entry.duplicate && !function.compiler_builtin_owner {
                    continue;
                }
                inventory.insert_selected_function(
                    &mut published_functions,
                    identity,
                    Arc::clone(function),
                );
            }
            for property in &package.properties {
                if property.declaration.is_static {
                    // A static top-level declaration is a companion extension; one without a
                    // classifier receiver names nothing it could be called through.
                    if let Some(classifier) = companion_receiver(&property.declaration.receiver) {
                        inventory
                            .companion_properties
                            .entry(classifier)
                            .or_default()
                            .push(CompanionExtension {
                                package: identity,
                                loaded: property.clone(),
                            });
                    }
                    continue;
                }
                inventory
                    .properties
                    .entry(identity)
                    .or_default()
                    .push(property.clone());
            }
            for (classifier, loaded) in &package.classes {
                let classifier = *classifier;
                if loaded.hidden {
                    inventory
                        .hidden_classifiers
                        .entry(classifier)
                        .or_insert_with(|| loaded.clone());
                    continue;
                }
                for function in loaded.functions.iter().chain(&loaded.associated_functions) {
                    inventory.intrinsics.insert(function);
                }
                let selected = inventory
                    .classifiers
                    .get(&classifier)
                    .is_none_or(|current| !current.internal_friend && loaded.internal_friend);
                if selected {
                    if let Some(previous) = inventory.classifiers.insert(classifier, loaded.clone())
                    {
                        // Nested aliases are one facet of their owning classifier. Replacing an
                        // inaccessible same-FQN classifier must replace, not merge, those facets.
                        for alias in &previous.type_aliases {
                            inventory.type_aliases.remove(&alias.identity);
                        }
                    }
                    for alias in &inventory.classifiers[&classifier].type_aliases {
                        inventory.type_aliases.insert(alias.identity, alias.clone());
                    }
                }
            }
        }
        inventory
    }

    /// A package no fragment of which could be decoded or loaded.
    pub(super) fn empty() -> Self {
        Self::from_loaded_packages(std::iter::empty())
    }

    /// The target intrinsics this package's metadata declares.
    pub(super) fn intrinsics(&self) -> &KlibIntrinsicFacts {
        &self.intrinsics
    }

    /// Record the file-local identity the serialized IR gives each private external of this
    /// package that it publishes a public identity for. `file_private` lists, for every file-private
    /// intrinsic, its file-local identity and the public identity its metadata declares.
    pub(super) fn attach_file_local_identities(
        &mut self,
        file_private: &[(
            crate::libraries::KlibDependencyCallable,
            crate::libraries::KlibDependencyCallable,
        )],
    ) {
        for (file_local, public) in file_private {
            let (
                crate::libraries::KlibDeclarationSignature::FileLocal { file, slot },
                crate::libraries::KlibDeclarationSignature::Public(signature),
            ) = (&file_local.declaration, &public.declaration)
            else {
                continue;
            };
            for (_, loaded) in &mut self.private_externals {
                if loaded.module.as_deref() == Some(public.module.as_str())
                    && &loaded.signature == signature
                    && loaded.file_local != Some((*file, *slot))
                {
                    Arc::make_mut(loaded).file_local = Some((*file, *slot));
                }
            }
        }
    }

    /// Publish a loaded function in the namespace selected by its own metadata, and record that
    /// namespace in `published` so a later stdlib declaration can withdraw it.
    fn insert_function(
        &mut self,
        published: &mut PublishedFunctions,
        package: TypeName,
        function: Arc<LoadedFunction>,
    ) {
        if function.declaration.is_static {
            // A static top-level declaration is a companion extension; one without a classifier
            // receiver names nothing it could be called through.
            if let Some(classifier) = companion_receiver(&function.declaration.receiver) {
                published.record(&function, FunctionStore::Companion(classifier));
                self.companion_functions
                    .entry(classifier)
                    .or_default()
                    .push(CompanionExtension {
                        package,
                        loaded: function,
                    });
            }
            return;
        }
        published.record(&function, FunctionStore::Package(package));
        self.functions.entry(package).or_default().push(function);
    }

    /// Publish a function unless the compilation-designated stdlib already owns its signature.
    ///
    /// The public signature is the shared serialized identity, but it omits result type and source
    /// modifiers such as `operator`. Authority therefore belongs to the complete stdlib declaration,
    /// not just a boolean copied onto whichever dependency metadata happened to be read first.
    /// Removing from both publication stores also keeps the declaration in the namespace selected
    /// by its authoritative placement metadata.
    fn insert_selected_function(
        &mut self,
        published: &mut PublishedFunctions,
        package: TypeName,
        function: Arc<LoadedFunction>,
    ) {
        let signature = &function.signature;
        if !function.compiler_builtin_owner {
            if published.authoritative.contains(signature) {
                return;
            }
        } else {
            published.authoritative.remove(signature);
            for store in published.stores.remove(signature).unwrap_or_default() {
                match store {
                    FunctionStore::Package(package) => {
                        if let Some(functions) = self.functions.get_mut(&package) {
                            functions.retain(|prior| &prior.signature != signature);
                            if functions.is_empty() {
                                self.functions.remove(&package);
                            }
                        }
                    }
                    FunctionStore::Companion(classifier) => {
                        if let Some(functions) = self.companion_functions.get_mut(&classifier) {
                            functions.retain(|prior| &prior.loaded.signature != signature);
                            if functions.is_empty() {
                                self.companion_functions.remove(&classifier);
                            }
                        }
                    }
                }
            }
        }
        self.insert_function(published, package, function);
    }

    /// The top-level declarations whose IR holds a parameter default that metadata says exists:
    /// a defaulted function, or a classifier with a defaulted constructor or member.
    pub(super) fn default_selection(&self) -> DefaultSelection {
        let mut wanted = DefaultSelection::default();
        let functions = self.functions.values().flatten().chain(
            self.companion_functions
                .values()
                .flatten()
                .map(|extension| &extension.loaded),
        );
        for function in functions {
            if function.compiler_builtin_owner {
                wanted
                    .select_authoritative_function(function.module.as_deref(), &function.signature);
            }
            if function.declaration.param_defaults.contains(&true) {
                wanted.insert(function.module.as_deref(), &function.signature);
            }
        }
        for classifier in self.classifiers.values() {
            let constructors = classifier
                .declared_constructors()
                .filter(|constructor| constructor.declaration.param_defaults.contains(&true))
                .map(|constructor| &constructor.signature);
            let members = classifier
                .functions
                .iter()
                .chain(&classifier.associated_functions)
                .filter(|function| function.declaration.param_defaults.contains(&true))
                .map(|function| &function.signature);
            constructors
                .chain(members)
                .for_each(|signature| wanted.insert(classifier.module.as_deref(), signature));
        }
        wanted
    }

    /// Every function this package publishes: top-level, companion extension, member and
    /// companion-block member.
    fn published_functions(&self) -> impl Iterator<Item = &LoadedFunction> {
        self.functions
            .values()
            .flatten()
            .map(Arc::as_ref)
            .chain(
                self.companion_functions
                    .values()
                    .flatten()
                    .map(|extension| extension.loaded.as_ref()),
            )
            .chain(
                self.classifiers
                    .values()
                    .flat_map(|classifier| classifier.functions.iter()),
            )
            .chain(
                self.classifiers
                    .values()
                    .flat_map(|classifier| classifier.associated_functions.iter()),
            )
    }

    /// Read the constant defaults `modules` declare in their serialized IR for what this package
    /// publishes, and give them to it. A declaration is read from the modules in input order, as
    /// one whole-inventory pass over them would.
    pub(super) fn attach_ir_defaults<'a>(
        &mut self,
        modules: impl Iterator<Item = (&'a str, bool, &'a Arc<KlibIrModuleTrees>)> + Clone,
    ) {
        if modules.clone().next().is_none() {
            return;
        }
        let selection = self.default_selection();
        let mut defaults = ParameterDefaults::default();
        for (module, signature) in self.default_candidates() {
            let signature = KlibIrSignature::Public(signature);
            for (declaring, compiler_builtin_owner, trees) in modules.clone() {
                if declaring == module {
                    defaults.add_function(
                        module.as_str(),
                        trees,
                        &signature,
                        &selection,
                        compiler_builtin_owner,
                    );
                }
            }
        }
        self.attach_defaults(&defaults);
    }

    /// The module and signature of every function, constructor and member this package publishes
    /// with a module, whose defaults its IR may declare.
    fn default_candidates(&self) -> Vec<(String, KlibPublicIdSignature)> {
        let mut candidates = Vec::new();
        let mut add = |module: &Option<String>, signature: &KlibPublicIdSignature| {
            if let Some(module) = module {
                candidates.push((module.clone(), signature.clone()));
            }
        };
        for function in self.published_functions() {
            add(&function.module, &function.signature);
        }
        for classifier in self.classifiers.values() {
            for constructor in classifier
                .constructors
                .iter()
                .chain(&classifier.private_constructors)
            {
                add(&classifier.module, &constructor.signature);
            }
        }
        candidates
    }

    /// Give every function the constant defaults its library's IR declares for it. A declaration
    /// whose defaults are already what the IR declares stays shared with the other input sets that
    /// include its archive; only one that changes is copied.
    pub(super) fn attach_defaults(&mut self, defaults: &ParameterDefaults) {
        let attach = |function: &mut Arc<LoadedFunction>| {
            let declared = function_defaults(defaults, function);
            if function.defaults != declared {
                Arc::make_mut(function).defaults = declared;
            }
        };
        self.functions.values_mut().flatten().for_each(attach);
        self.companion_functions
            .values_mut()
            .flatten()
            .for_each(|extension| attach(&mut extension.loaded));
        for classifier in self.classifiers.values_mut() {
            if !classifier_defaults_differ(classifier, defaults) {
                continue;
            }
            let classifier = Arc::make_mut(classifier);
            for constructor in classifier
                .constructors
                .iter_mut()
                .chain(&mut classifier.private_constructors)
            {
                let signature = KlibIrSignature::Public(constructor.signature.clone());
                constructor.defaults = defaults.of(classifier.module.as_deref(), &signature);
            }
            for function in classifier
                .functions
                .iter_mut()
                .chain(&mut classifier.associated_functions)
            {
                function.defaults = function_defaults(defaults, function);
            }
        }
    }

    /// The top-level functions `package` declares under `name`, in library order.
    pub(super) fn functions<'a>(
        &'a self,
        package: TypeName,
        name: &'a str,
    ) -> impl Iterator<Item = &'a LoadedFunction> {
        self.functions
            .get(&package)
            .into_iter()
            .flatten()
            .map(Arc::as_ref)
            .filter(move |function| function.declaration.name == name)
    }

    /// The top-level functions of `module` that call a C function directly. An interop library
    /// declares them in its metadata alone: it serializes no IR for them, as it has no body to
    /// give them.
    pub(super) fn direct_c_function_signatures<'a>(
        &'a self,
        module: &'a str,
    ) -> impl Iterator<Item = &'a KlibPublicIdSignature> {
        self.functions
            .values()
            .flatten()
            .filter(move |function| {
                function.direct_c_function.is_some() && function.module.as_deref() == Some(module)
            })
            .map(|function| &function.signature)
    }

    /// The accessors of `module`'s C struct classes that read or write a member in place. An
    /// interop library declares them in its metadata alone: it serializes no IR for them.
    pub(super) fn struct_member_accessor_signatures<'a>(
        &'a self,
        module: &'a str,
    ) -> impl Iterator<Item = KlibAccessorIdSignature> + 'a {
        self.classifiers
            .values()
            .flat_map(|classifier| classifier.properties.iter())
            .filter(move |property| property.module.as_deref() == Some(module))
            .flat_map(|property| {
                [
                    property.getter_member.map(|_| property.getter.clone()),
                    property.setter_member.and_then(|_| property.setter.clone()),
                ]
            })
            .flatten()
    }

    /// The getters of `module`'s top-level properties that read a C global through the address a
    /// C function returns. An interop library declares them in its metadata alone: it
    /// serializes no IR for them.
    pub(super) fn dereferencing_getter_signatures<'a>(
        &'a self,
        module: &'a str,
    ) -> impl Iterator<Item = KlibAccessorIdSignature> + 'a {
        self.properties
            .values()
            .flatten()
            .filter(move |property| {
                property.getter_dereference.is_some() && property.module.as_deref() == Some(module)
            })
            .map(|property| property.getter.clone())
    }

    /// The getters of the `const val` properties of the Native interop library `module`. It
    /// serializes no IR for them: a body reads their value from the metadata.
    pub(super) fn constant_getter_signatures<'a>(
        &'a self,
        module: &'a str,
    ) -> impl Iterator<Item = KlibAccessorIdSignature> + 'a {
        self.properties
            .values()
            .flatten()
            .filter(move |property| {
                property.declaration.constant.is_some()
                    && property.module.as_deref() == Some(module)
            })
            .map(|property| property.getter.clone())
    }

    /// The classes of the Native interop library `module`, each with its direct supertypes. The
    /// library serializes no IR for them, so a member one inherits is found through these.
    pub(super) fn interop_class_supertypes<'a>(
        &'a self,
        module: &'a str,
    ) -> impl Iterator<Item = (&'a KlibPublicIdSignature, Vec<TypeName>)> + 'a {
        self.classifiers
            .values()
            .filter(move |classifier| {
                classifier.native_interop_library && classifier.module.as_deref() == Some(module)
            })
            .map(|classifier| {
                (
                    &classifier.signature,
                    classifier.shape.supertypes.iter().collect(),
                )
            })
    }

    /// The published function with this exact module-qualified serialized identity and its
    /// authoritative namespace placement.
    /// This is a reverse identity join for dependency-body linking, not a namespace/name lookup.
    pub(super) fn dependency_function(
        &self,
        identity: &crate::libraries::KlibDependencyCallable,
    ) -> Option<(crate::libraries::CallablePlacement, &LoadedFunction)> {
        let crate::libraries::KlibDeclarationSignature::Public(signature) = &identity.declaration
        else {
            return None;
        };
        Some(
            match self
                .dependency_identities()
                .function(&identity.module, signature)?
            {
                PublishedFunction::Shared(Store::Package { package, index }) => (
                    crate::libraries::CallablePlacement::Package(package),
                    &self.functions[&package][index],
                ),
                PublishedFunction::PrivateExternal { index } => {
                    let (package, function) = &self.private_externals[index];
                    (
                        crate::libraries::CallablePlacement::Package(*package),
                        function,
                    )
                }
                PublishedFunction::PrivateMember { classifier, index } => {
                    let loaded = self.identified_class(classifier, &identity.module);
                    (
                        crate::libraries::CallablePlacement::Member {
                            owner: classifier,
                            owner_is_interface: loaded.shape.is_interface(),
                        },
                        &loaded.private_externals[index],
                    )
                }
                PublishedFunction::Shared(Store::Companion { classifier, index }) => {
                    let extension = &self.companion_functions[&classifier][index];
                    (extension.placement(classifier), &extension.loaded)
                }
                PublishedFunction::Shared(Store::Member { classifier, index }) => {
                    let loaded = self.identified_class(classifier, &identity.module);
                    (
                        crate::libraries::CallablePlacement::Member {
                            owner: classifier,
                            owner_is_interface: loaded.shape.is_interface(),
                        },
                        &loaded.functions[index],
                    )
                }
                PublishedFunction::Shared(Store::Associated { classifier, index }) => (
                    crate::libraries::CallablePlacement::Associated {
                        classifier,
                        declaration_owner: crate::types::SemanticCallableOwner::Classifier(
                            classifier,
                        ),
                        access_owner: Some(classifier),
                    },
                    &self
                        .identified_class(classifier, &identity.module)
                        .associated_functions[index],
                ),
            },
        )
    }

    /// The class of an exact dependency identity: the published or the hidden class that
    /// `module` declares. Two modules may declare a class of one qualified name, so the name
    /// alone does not identify it.
    fn identified_class(&self, classifier: TypeName, module: &str) -> &LoadedClassifier {
        [
            self.classifiers.get(&classifier),
            self.hidden_classifiers.get(&classifier),
        ]
        .into_iter()
        .flatten()
        .find(|class| class.module.as_deref() == Some(module))
        .expect("an identity indexes a class its module declares")
    }

    fn dependency_identities(&self) -> &DependencyIdentities {
        self.dependency_identities
            .get_or_init(|| DependencyIdentities::of(self))
    }

    /// The class contract of the published class `classifier`, the class a singleton edge
    /// dispatches to. A hidden class has none by name: only its exact dependency identity names it
    /// (`dependency_declaring_class`).
    pub(super) fn class_body_contract(
        &self,
        classifier: TypeName,
    ) -> Option<crate::libraries::KlibBodyClassContract> {
        let class = self.classifiers.get(&classifier)?;
        Some(class.body_contract(classifier, class.module.clone()?))
    }

    /// The actual declaration container, joined by exact callable identity, not a classifier
    /// spelling recovered from its receiver. Associated declarations are not instance members.
    pub(super) fn dependency_declaring_class(
        &self,
        identity: &crate::libraries::KlibDependencyCallable,
    ) -> Option<(TypeName, &LoadedClassifier)> {
        let identities = self.dependency_identities();
        let owner = match &identity.declaration {
            crate::libraries::KlibDeclarationSignature::Public(signature) => {
                identities.function_owner(&identity.module, signature)
            }
            crate::libraries::KlibDeclarationSignature::Accessor(accessor) => {
                identities.accessor_owner(&identity.module, accessor)
            }
            // A file-private function is top-level; no class declares one.
            crate::libraries::KlibDeclarationSignature::FileLocal { .. } => None,
        }?;
        Some((owner, self.identified_class(owner, &identity.module)))
    }

    /// The constructor serialized under exactly `identity`, with the class that declares it.
    pub(super) fn dependency_constructor(
        &self,
        identity: &crate::libraries::KlibDependencyCallable,
    ) -> Option<(
        TypeName,
        &LoadedClassifier,
        &super::super::classifier_signatures::LoadedConstructor,
    )> {
        let crate::libraries::KlibDeclarationSignature::Public(signature) = &identity.declaration
        else {
            return None;
        };
        let (classifier, position) = self
            .dependency_identities()
            .constructor(&identity.module, signature)?;
        let loaded = self.identified_class(classifier, &identity.module);
        Some((
            classifier,
            loaded,
            loaded.declared_constructors().nth(position)?,
        ))
    }

    /// The one constructor this package publishes under `signature`, whichever module declares
    /// it, with its class. `None` when no constructor or more than one carries it.
    pub(super) fn sole_constructor(
        &self,
        signature: &KlibPublicIdSignature,
    ) -> Option<(
        TypeName,
        &LoadedClassifier,
        &super::super::classifier_signatures::LoadedConstructor,
    )> {
        let mut declared = self.classifiers.iter().flat_map(|(identity, classifier)| {
            classifier
                .declared_constructors()
                .filter(|constructor| constructor.signature == *signature)
                .map(move |constructor| (*identity, classifier.as_ref(), constructor))
        });
        let sole = declared.next()?;
        declared.next().is_none().then_some(sole)
    }

    /// The enum class whose implicit `values`, `valueOf` or `entries` getter is serialized under
    /// exactly `identity`.
    pub(super) fn dependency_enum_member(
        &self,
        identity: &crate::libraries::KlibDependencyCallable,
    ) -> Option<(TypeName, &LoadedClassifier)> {
        let classifier = self
            .dependency_identities()
            .enum_member(&identity.module, &identity.declaration)?;
        Some((
            classifier,
            self.identified_class(classifier, &identity.module),
        ))
    }

    /// The property whose getter or setter is serialized under exactly `identity`, at its
    /// placement, with the class that declares it as a member or companion-block member.
    pub(super) fn dependency_property(
        &self,
        identity: &crate::libraries::KlibDependencyCallable,
    ) -> Option<(
        crate::libraries::CallablePlacement,
        &LoadedProperty,
        Option<&LoadedClassifier>,
    )> {
        let crate::libraries::KlibDeclarationSignature::Accessor(accessor) = &identity.declaration
        else {
            return None;
        };
        Some(
            match self
                .dependency_identities()
                .property(&identity.module, accessor)?
            {
                PropertyStore::Shared(Store::Package { package, index }) => (
                    crate::libraries::CallablePlacement::Package(package),
                    &self.properties[&package][index],
                    None,
                ),
                PropertyStore::Shared(Store::Companion { classifier, index }) => {
                    let extension = &self.companion_properties[&classifier][index];
                    (extension.placement(classifier), &extension.loaded, None)
                }
                PropertyStore::Shared(Store::Member { classifier, index }) => {
                    let loaded = self.identified_class(classifier, &identity.module);
                    (
                        crate::libraries::CallablePlacement::Member {
                            owner: classifier,
                            owner_is_interface: loaded.shape.is_interface(),
                        },
                        &loaded.properties[index],
                        Some(loaded),
                    )
                }
                PropertyStore::Shared(Store::Associated { classifier, index }) => {
                    let loaded = self.identified_class(classifier, &identity.module);
                    (
                        super::super::classifier_records::block_member_placement(classifier),
                        &loaded.associated_properties[index],
                        Some(loaded),
                    )
                }
                PropertyStore::Private { classifier, index } => {
                    let loaded = self.identified_class(classifier, &identity.module);
                    (
                        crate::libraries::CallablePlacement::Member {
                            owner: classifier,
                            owner_is_interface: loaded.shape.is_interface(),
                        },
                        &loaded.private_properties[index],
                        Some(loaded),
                    )
                }
            },
        )
    }

    /// The top-level properties `package` declares under `name`, in library order.
    pub(super) fn properties<'a>(
        &'a self,
        package: TypeName,
        name: &'a str,
    ) -> impl Iterator<Item = &'a LoadedProperty> {
        self.properties
            .get(&package)
            .into_iter()
            .flatten()
            .map(Arc::as_ref)
            .filter(move |property| property.declaration.name == name)
    }

    /// Every published top-level function with its package, in no particular order.
    #[cfg(test)]
    pub(super) fn all_functions(&self) -> impl Iterator<Item = (TypeName, &LoadedFunction)> {
        self.functions
            .iter()
            .flat_map(|(package, functions)| functions.iter().map(move |f| (*package, f.as_ref())))
    }

    /// Every published top-level property with its package, in no particular order.
    #[cfg(test)]
    pub(super) fn all_properties(&self) -> impl Iterator<Item = (TypeName, &LoadedProperty)> {
        self.properties.iter().flat_map(|(package, properties)| {
            properties.iter().map(move |p| (*package, p.as_ref()))
        })
    }

    /// Every published class with its identity, in no particular order.
    pub(super) fn all_classifiers(&self) -> impl Iterator<Item = (TypeName, &LoadedClassifier)> {
        self.classifiers
            .iter()
            .map(|(identity, classifier)| (*identity, classifier.as_ref()))
    }

    /// Every companion extension function with the classifier it is named through.
    #[cfg(test)]
    pub(super) fn all_companion_functions(
        &self,
    ) -> impl Iterator<Item = (TypeName, &CompanionExtension<Arc<LoadedFunction>>)> {
        self.companion_functions
            .iter()
            .flat_map(|(classifier, extensions)| extensions.iter().map(move |e| (*classifier, e)))
    }

    /// Every companion extension property with the classifier it is named through.
    #[cfg(test)]
    pub(super) fn all_companion_properties(
        &self,
    ) -> impl Iterator<Item = (TypeName, &CompanionExtension<Arc<LoadedProperty>>)> {
        self.companion_properties
            .iter()
            .flat_map(|(classifier, extensions)| extensions.iter().map(move |e| (*classifier, e)))
    }

    /// The published class with exactly this identity.
    pub(super) fn classifier(&self, identity: TypeName) -> Option<&LoadedClassifier> {
        self.classifiers.get(&identity).map(Arc::as_ref)
    }

    /// The type alias declared with exactly this qualified identity.
    pub(super) fn type_alias(&self, identity: TypeName) -> Option<&AliasExpansion> {
        self.type_aliases.get(&identity)
    }

    /// The companion extension functions `package` declares under `name`, each with the classifier
    /// it is named through.
    pub(super) fn companion_functions<'a>(
        &'a self,
        package: TypeName,
        name: &'a str,
    ) -> impl Iterator<Item = (TypeName, &'a CompanionExtension<Arc<LoadedFunction>>)> {
        declared_companion_extensions(&self.companion_functions, package, name)
    }

    /// The companion extension properties `package` declares under `name`, each with the
    /// classifier it is named through.
    pub(super) fn companion_properties<'a>(
        &'a self,
        package: TypeName,
        name: &'a str,
    ) -> impl Iterator<Item = (TypeName, &'a CompanionExtension<Arc<LoadedProperty>>)> {
        declared_companion_extensions(&self.companion_properties, package, name)
    }
}

/// The extensions in `by_classifier` that `package` declares under `name`, with their classifier.
fn declared_companion_extensions<'a, T: CompanionDeclaration>(
    by_classifier: &'a HashMap<TypeName, Vec<CompanionExtension<T>>>,
    package: TypeName,
    name: &'a str,
) -> impl Iterator<Item = (TypeName, &'a CompanionExtension<T>)> {
    by_classifier
        .iter()
        .flat_map(move |(classifier, extensions)| {
            extensions
                .iter()
                .filter(move |extension| {
                    extension.package == package && extension.loaded.declared_name() == name
                })
                .map(move |extension| (*classifier, extension))
        })
}

/// The source name of a loaded companion extension declaration.
trait CompanionDeclaration {
    fn declared_name(&self) -> &str;
}

impl<T: CompanionDeclaration> CompanionDeclaration for Arc<T> {
    fn declared_name(&self) -> &str {
        (**self).declared_name()
    }
}

impl CompanionDeclaration for LoadedFunction {
    fn declared_name(&self) -> &str {
        &self.declaration.name
    }
}

impl CompanionDeclaration for LoadedProperty {
    fn declared_name(&self) -> &str {
        &self.declaration.name
    }
}

/// The constant defaults `defaults` holds for `function`.
fn function_defaults(
    defaults: &ParameterDefaults,
    function: &LoadedFunction,
) -> super::super::parameter_defaults::DeclaredDefaults {
    let signature = KlibIrSignature::Public(function.signature.clone());
    defaults.of(function.module.as_deref(), &signature)
}

/// Whether any constructor or member of `classifier` holds other defaults than `defaults` declares.
fn classifier_defaults_differ(classifier: &LoadedClassifier, defaults: &ParameterDefaults) -> bool {
    let constructors = classifier
        .constructors
        .iter()
        .chain(&classifier.private_constructors)
        .any(|constructor| {
            let signature = KlibIrSignature::Public(constructor.signature.clone());
            constructor.defaults != defaults.of(classifier.module.as_deref(), &signature)
        });
    constructors
        || classifier
            .functions
            .iter()
            .chain(&classifier.associated_functions)
            .any(|function| function.defaults != function_defaults(defaults, function))
}
