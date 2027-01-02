//! The merged declaration inventory of a set of KLIB libraries.
//!
//! The inventory is a set of packages. Opening it lists every package an archive serializes and
//! decodes none of them: a package is decoded, loaded and merged the first time a lookup, a
//! dependency link or an intrinsic query reaches it, and is then kept for every compilation over
//! the same inputs. Everything the inventory publishes about a declaration is decided within its
//! declaring package (see [`merged`]), so asking for one package never needs another.

use crate::fx_hash::{HashMap, HashSet};
use crate::metadata::id_signature::KlibAccessorIdSignature;
use std::sync::{Arc, Mutex, OnceLock};

mod dependency_identities;
mod loaded_packages;
mod merged;
mod package_sources;

pub(super) use loaded_packages::{load_packages, DeclaredSignatures, LoadedPackage};
pub(super) use package_sources::{ArchiveIndex, ArchivePackage, ArchiveRole};

use merged::MergedPackage;

use super::classifier_signatures::LoadedClassifier;
use super::declaration_signatures::{KlibLibraryError, LoadedFunction, LoadedProperty};
use super::target_intrinsics::{
    KlibIntrinsicCallable, KlibIntrinsicFacts, LoadedIntrinsics, TargetIntrinsicPlatform,
};
use crate::libraries::{AliasExpansion, KlibDeclarationSignature, KlibDependencyCallable};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::metadata::klib_ir::KlibIrModuleTrees;
use crate::metadata::semantic::KotlinPackage;
use crate::types::{existing_type_name_child, type_name, type_name_child, TypeName};

/// A companion extension (`companion fun C.name()`, `companion val C.name`), joined with the
/// package that declares it. It is named through the classifier `C` itself, not through a value of
/// `C`, and only where its package's declaration is in scope, so it is published with that
/// package's record rather than as one of the package's callables.
pub(super) struct CompanionExtension<T> {
    pub(super) package: TypeName,
    pub(super) loaded: T,
}

impl<T> CompanionExtension<T> {
    /// The semantic placement shared by namespace publication and exact dependency linking.
    pub(super) fn placement(&self, classifier: TypeName) -> crate::libraries::CallablePlacement {
        crate::libraries::CallablePlacement::Associated {
            classifier,
            declaration_owner: crate::types::SemanticCallableOwner::Package(self.package),
            access_owner: None,
        }
    }
}

/// One decoded package fragment with the archive authority needed while its declarations are
/// loaded and normalized. Keeping these facts named prevents tuple position from becoming an
/// accidental provider contract as archive semantics grow.
pub(super) struct ArchivePackageInput {
    pub(super) segments: Vec<String>,
    pub(super) package: KotlinPackage,
    pub(super) compiler_builtin_owner: bool,
    pub(super) internal_friend: bool,
    pub(super) module: Option<String>,
    pub(super) intrinsic_platform: Option<TargetIntrinsicPlatform>,
    pub(super) native_interop_library: bool,
    /// The serialized IR functions of the fragment's library, which pair a function with its
    /// compiled entry.
    pub(super) compiled: super::compiled_entries::CompiledEntries,
}

/// One package fragment before target-stdlib facts are attached.
///
/// In order: package segments, the decoded package, stdlib authority, friend visibility, and the
/// declaring module when the fragment came from an archive.
type PackageInput = (Vec<String>, KotlinPackage, bool, bool, Option<String>);

const WASM_DEFAULT_IMPORT_PACKAGES: &[&str] = &["kotlin.js"];

/// The classifier a companion extension names through its receiver; loading proved the receiver
/// a plain class type.
fn companion_receiver(
    receiver: &Option<crate::metadata::semantic::KotlinType>,
) -> Option<TypeName> {
    receiver
        .as_ref()
        .and_then(|receiver| receiver.internal())
        .map(type_name)
}

/// The serialized IR of one module, which a package consults for the parameter defaults of the
/// declarations it merges.
struct IrModule {
    module: String,
    compiler_builtin_owner: bool,
    trees: Arc<KlibIrModuleTrees>,
}

/// What merging a package reads besides its own fragments: the serialized IR of every module, in
/// input order, and the identity each file-private intrinsic is published under.
#[derive(Default)]
struct MergeContext {
    ir_modules: Vec<IrModule>,
    file_private: Vec<(KlibDependencyCallable, KlibDependencyCallable)>,
}

/// One package: where its fragments come from, and the merge of them once something asked.
struct Slot {
    sources: Vec<Arc<ArchivePackage>>,
    merged: OnceLock<MergedPackage>,
}

/// Every package of the inventory, merged on demand. Shared with the intrinsic facts, which
/// answer an identity by merging only the package that declares it.
struct Packages {
    slots: HashMap<TypeName, Slot>,
    context: Mutex<Arc<MergeContext>>,
    /// The first failure to decode or load a package; reported when the compilation starts to
    /// emit, as a failure to decode a library's IR is.
    failure: Mutex<Option<String>>,
}

impl Packages {
    fn context(&self) -> Arc<MergeContext> {
        Arc::clone(
            &self
                .context
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()),
        )
    }

    fn record_failure(&self, failure: &str) {
        self.failure
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_or_insert_with(|| failure.to_owned());
    }

    /// The merge of `package`, made by the first caller and shared afterwards.
    fn merged(&self, package: TypeName) -> Option<&MergedPackage> {
        let slot = self.slots.get(&package)?;
        Some(slot.merged.get_or_init(|| self.merge(slot)))
    }

    /// Load `slot`'s fragments in input order and merge them as one inventory would.
    fn merge(&self, slot: &Slot) -> MergedPackage {
        let mut loaded = Vec::with_capacity(slot.sources.len());
        for source in &slot.sources {
            match source.loaded() {
                Ok(archive) => loaded.push(archive),
                Err(failure) => {
                    self.record_failure(&failure);
                    return MergedPackage::empty();
                }
            }
        }
        let mut merged = MergedPackage::from_loaded_packages(
            loaded.iter().flat_map(|archive| &archive.packages),
        );
        let context = self.context();
        merged.attach_file_local_identities(&context.file_private);
        merged.attach_ir_defaults(
            context
                .ir_modules
                .iter()
                .map(|ir| (ir.module.as_str(), ir.compiler_builtin_owner, &ir.trees)),
        );
        merged
    }

    /// Every package, merged.
    fn all_merged(&self) -> impl Iterator<Item = &MergedPackage> {
        self.slots
            .keys()
            .filter_map(|package| self.merged(*package))
    }
}

impl LoadedIntrinsics for Packages {
    fn callable(&self, identity: &KlibDependencyCallable) -> Option<&KlibIntrinsicCallable> {
        let package = declaring_package(&identity.declaration)?;
        self.merged(package)?.intrinsics().get(identity)
    }

    fn callables(&self) -> Vec<&KlibIntrinsicCallable> {
        self.all_merged()
            .flat_map(|merged| merged.intrinsics().callables())
            .collect()
    }
}

/// The package a serialized declaration belongs to, which every signature names.
fn declaring_package(declaration: &KlibDeclarationSignature) -> Option<TypeName> {
    let package = match declaration {
        KlibDeclarationSignature::Public(signature) => signature.package(),
        KlibDeclarationSignature::Accessor(accessor) => accessor.property().package(),
        // A file-private declaration is named through the public identity its metadata declares.
        KlibDeclarationSignature::FileLocal { .. } => return None,
    };
    Some(loaded_packages::package_identity(package.segments()))
}

/// Loaded declarations by package, plus every package namespace a qualifier walk may pass
/// through.
pub(super) struct PackageInventory {
    packages: Arc<Packages>,
    /// Each declared package and all of its enclosing packages. The root package is not listed:
    /// it is not a child of any namespace.
    namespaces: HashSet<TypeName>,
    /// The target intrinsics the serialized IR authenticates, and the way to the ones a
    /// package's metadata declares.
    intrinsics: KlibIntrinsicFacts,
    /// The packages the selected target stdlib makes default imports of every source file.
    /// Kotlin/Wasm imports `kotlin.js.*` on both of its targets, as kotlinc's
    /// `WasmPlatformAnalyzerServices` does.
    default_import_packages: &'static [&'static str],
    /// The classes Kotlin/Native synthesizes for the C structs the libraries forward-declare
    /// without defining; no KLIB serializes them.
    forward_declared_structs: HashSet<TypeName>,
}

impl PackageInventory {
    fn over(
        slots: HashMap<TypeName, Slot>,
        namespaces: HashSet<TypeName>,
        default_import_packages: &'static [&'static str],
    ) -> Self {
        let packages = Arc::new(Packages {
            slots,
            context: Mutex::new(Arc::default()),
            failure: Mutex::new(None),
        });
        let mut intrinsics = KlibIntrinsicFacts::default();
        intrinsics.attach_loaded(Arc::clone(&packages) as Arc<dyn LoadedIntrinsics>);
        Self {
            packages,
            namespaces,
            intrinsics,
            default_import_packages,
            forward_declared_structs: HashSet::default(),
        }
    }

    /// Declare the classes of the C structs a library's manifest lists as forward-declared.
    pub(super) fn attach_forward_declarations<'a>(
        &mut self,
        names: impl IntoIterator<Item = &'a str>,
    ) {
        for class in names
            .into_iter()
            .filter_map(crate::libraries::forward_declarations::struct_class_named)
        {
            self.forward_declared_structs.insert(class);
        }
        if !self.forward_declared_structs.is_empty() {
            declare_package(
                &mut self.namespaces,
                &["cnames".to_owned(), "structs".to_owned()],
            );
        }
    }

    /// Whether `identity` is a C struct some library forward-declares.
    pub(super) fn is_forward_declared_struct(&self, identity: TypeName) -> bool {
        self.forward_declared_structs.contains(&identity)
    }

    /// The inventory of the packages `archives` serialize. Their fragments are listed, not
    /// decoded: a package is loaded when something first asks for it.
    pub(super) fn of_archives<'a>(archives: impl IntoIterator<Item = &'a ArchiveIndex>) -> Self {
        let mut slots: HashMap<TypeName, Slot> = HashMap::default();
        let mut namespaces = HashSet::default();
        let mut default_import_packages: &'static [&'static str] = &[];
        for archive in archives {
            for source in &archive.packages {
                declare_package(&mut namespaces, source.segments());
                if source.intrinsic_platform() == Some(TargetIntrinsicPlatform::Wasm) {
                    default_import_packages = WASM_DEFAULT_IMPORT_PACKAGES;
                }
                slots
                    .entry(source.identity())
                    .or_insert_with(|| Slot {
                        sources: Vec::new(),
                        merged: OnceLock::new(),
                    })
                    .sources
                    .push(Arc::clone(source));
            }
        }
        Self::over(slots, namespaces, default_import_packages)
    }

    pub(super) fn from_packages(
        packages: Vec<(Vec<String>, KotlinPackage, bool)>,
    ) -> Result<Self, KlibLibraryError> {
        Self::from_package_inputs(
            packages
                .into_iter()
                .map(|(segments, package, compiler_builtin_owner)| {
                    (segments, package, compiler_builtin_owner, false, None)
                })
                .collect(),
        )
    }

    /// Build an inventory while retaining which archive supplied friend-visible internals.
    pub(super) fn from_package_inputs(
        packages: Vec<PackageInput>,
    ) -> Result<Self, KlibLibraryError> {
        Self::from_target_package_inputs(
            packages
                .into_iter()
                .map(
                    |(segments, package, builtins, friend, module)| ArchivePackageInput {
                        segments,
                        package,
                        compiler_builtin_owner: builtins,
                        internal_friend: friend,
                        module,
                        intrinsic_platform: None,
                        native_interop_library: false,
                        compiled: Default::default(),
                    },
                )
                .collect(),
        )
    }

    /// Build an archive inventory, retaining target-stdlib authority beside each fragment. Every
    /// fragment is loaded here.
    pub(super) fn from_target_package_inputs(
        packages: Vec<ArchivePackageInput>,
    ) -> Result<Self, KlibLibraryError> {
        let default_import_packages = if packages
            .iter()
            .any(|package| package.intrinsic_platform == Some(TargetIntrinsicPlatform::Wasm))
        {
            WASM_DEFAULT_IMPORT_PACKAGES
        } else {
            &[]
        };
        let loaded = load_packages(packages, &mut DeclaredSignatures::default())?;
        let mut namespaces = HashSet::default();
        let mut by_package: Vec<(TypeName, Vec<&LoadedPackage>)> = Vec::new();
        for package in &loaded {
            declare_package(&mut namespaces, &package.segments);
            let identity = loaded_packages::package_identity(&package.segments);
            match by_package.iter_mut().find(|(known, _)| *known == identity) {
                Some((_, fragments)) => fragments.push(package),
                None => by_package.push((identity, vec![package])),
            }
        }
        let slots = by_package
            .into_iter()
            .map(|(identity, fragments)| {
                let merged = OnceLock::new();
                let _ = merged.set(MergedPackage::from_loaded_packages(fragments));
                (
                    identity,
                    Slot {
                        sources: Vec::new(),
                        merged,
                    },
                )
            })
            .collect();
        Ok(Self::over(slots, namespaces, default_import_packages))
    }

    pub(super) fn default_import_packages(&self) -> &'static [&'static str] {
        self.default_import_packages
    }

    pub(super) fn intrinsic_facts(&self) -> &KlibIntrinsicFacts {
        &self.intrinsics
    }

    /// The first failure to decode or load a package that something asked for, as the message a
    /// failure to open the library would have carried.
    pub(super) fn package_failure(&self) -> Option<String> {
        self.packages
            .failure
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// Authenticate the target intrinsics `trees` declares, and remember its parameter defaults
    /// for the packages that declare the functions.
    pub(super) fn attach_ir_intrinsics(
        &mut self,
        module: &str,
        platform: Option<TargetIntrinsicPlatform>,
        trees: &KlibIrModuleTrees,
    ) {
        for (arena, function) in
            trees.functions_annotated(super::target_intrinsics::is_intrinsic_annotation)
        {
            self.intrinsics
                .insert_ir(module, platform, trees, arena, function);
        }
        // A file-private function is called by the file-local identity its body names, which its
        // published realization carries.
        let file_private: Vec<_> = self
            .intrinsics
            .file_private_identities()
            .map(|(file_local, public)| (file_local.clone(), public.clone()))
            .collect();
        self.update_context(|context| context.file_private = file_private);
        #[cfg(test)]
        self.attach_to_merged(|merged, context| {
            merged.attach_file_local_identities(&context.file_private)
        });
    }

    /// Make the serialized IR of `module` the source of the parameter defaults of the
    /// declarations it serializes, for every package merged from now on.
    pub(super) fn attach_ir_module(
        &mut self,
        module: &str,
        compiler_builtin_owner: bool,
        trees: Arc<KlibIrModuleTrees>,
    ) {
        self.update_context(|context| {
            context.ir_modules.push(IrModule {
                module: module.to_owned(),
                compiler_builtin_owner,
                trees,
            })
        });
    }

    fn update_context(&self, update: impl FnOnce(&mut MergeContext)) {
        let mut context = self
            .packages
            .context
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut next = MergeContext {
            ir_modules: context
                .ir_modules
                .iter()
                .map(|ir| IrModule {
                    module: ir.module.clone(),
                    compiler_builtin_owner: ir.compiler_builtin_owner,
                    trees: Arc::clone(&ir.trees),
                })
                .collect(),
            file_private: context.file_private.clone(),
        };
        update(&mut next);
        *context = Arc::new(next);
    }

    /// Run `attach` on every package merged so far. Only an inventory no compilation shares yet
    /// can be changed in place, and only tests build one whose packages are merged before the
    /// serialized IR is attached.
    #[cfg(test)]
    fn attach_to_merged(&mut self, attach: impl Fn(&mut MergedPackage, &MergeContext)) {
        let context = self.packages.context();
        self.intrinsics.detach_loaded();
        let packages = Arc::get_mut(&mut self.packages)
            .expect("an inventory under construction has no other owner");
        for slot in packages.slots.values_mut() {
            if let Some(merged) = slot.merged.get_mut() {
                attach(merged, &context);
            }
        }
        self.intrinsics
            .attach_loaded(Arc::clone(&self.packages) as Arc<dyn LoadedIntrinsics>);
    }

    /// The declarations whose IR holds a parameter default that metadata says exists, over every
    /// package.
    #[cfg(test)]
    pub(super) fn default_selection(&self) -> super::parameter_defaults::DefaultSelection {
        let mut wanted = super::parameter_defaults::DefaultSelection::default();
        for merged in self.packages.all_merged() {
            wanted.absorb(merged.default_selection());
        }
        wanted
    }

    /// Give every function the constant defaults `defaults` holds for it.
    #[cfg(test)]
    pub(super) fn attach_defaults(
        &mut self,
        defaults: &super::parameter_defaults::ParameterDefaults,
    ) {
        self.attach_to_merged(|merged, _| merged.attach_defaults(defaults));
    }

    fn merged(&self, package: TypeName) -> Option<&MergedPackage> {
        self.packages.merged(package)
    }

    /// The package that declares the class or alias `identity`: the nearest enclosing package,
    /// since a nested class lies inside its outermost class's package.
    fn declaring_merged(&self, identity: TypeName) -> Option<&MergedPackage> {
        let mut enclosing = identity.parent();
        loop {
            let candidate = enclosing.unwrap_or(TypeName::ROOT);
            if self.packages.slots.contains_key(&candidate) {
                return self.merged(candidate);
            }
            enclosing = Some(enclosing?.parent()?);
        }
    }

    /// Load `package`, which interns the identity of each declaration it publishes. A probe that
    /// reads only interned identities calls this first.
    pub(super) fn load_package(&self, package: TypeName) {
        let _ = self.merged(package);
    }

    pub(super) fn package_exists(&self, parent: TypeName, name: &str) -> bool {
        existing_type_name_child(parent, name).is_some_and(|child| self.namespaces.contains(&child))
    }

    /// The top-level functions `package` declares under `name`, in library order.
    pub(super) fn functions<'a>(
        &'a self,
        package: TypeName,
        name: &'a str,
    ) -> impl Iterator<Item = &'a LoadedFunction> {
        self.merged(package)
            .into_iter()
            .flat_map(move |merged| merged.functions(package, name))
    }

    /// The top-level functions of `module` that call a C function directly. An interop library
    /// declares them in its metadata alone: it serializes no IR for them, as it has no body to
    /// give them. Reads every package.
    pub(super) fn direct_c_function_signatures<'a>(
        &'a self,
        module: &'a str,
    ) -> impl Iterator<Item = &'a KlibPublicIdSignature> {
        self.packages
            .all_merged()
            .flat_map(move |merged| merged.direct_c_function_signatures(module))
    }

    /// The accessors of `module`'s C struct classes that read or write a member in place. An
    /// interop library declares them in its metadata alone: it serializes no IR for them. Reads
    /// every package.
    pub(super) fn struct_member_accessor_signatures<'a>(
        &'a self,
        module: &'a str,
    ) -> impl Iterator<Item = KlibAccessorIdSignature> + 'a {
        self.packages
            .all_merged()
            .flat_map(move |merged| merged.struct_member_accessor_signatures(module))
    }

    /// The getters of `module`'s top-level properties that read a C global through the address a
    /// C function returns. Reads every package.
    pub(super) fn dereferencing_getter_signatures<'a>(
        &'a self,
        module: &'a str,
    ) -> impl Iterator<Item = KlibAccessorIdSignature> + 'a {
        self.packages
            .all_merged()
            .flat_map(move |merged| merged.dereferencing_getter_signatures(module))
    }

    /// The getters of the `const val` properties of the Native interop library `module`.
    pub(super) fn constant_getter_signatures<'a>(
        &'a self,
        module: &'a str,
    ) -> impl Iterator<Item = KlibAccessorIdSignature> + 'a {
        self.packages
            .all_merged()
            .flat_map(move |merged| merged.constant_getter_signatures(module))
    }

    /// The direct supertypes of every class of the Native interop library `module`, by the
    /// identity each is serialized under. A supertype no library publishes is not listed.
    pub(super) fn interop_class_supertypes(
        &self,
        module: &str,
    ) -> Vec<(KlibPublicIdSignature, Vec<KlibPublicIdSignature>)> {
        self.packages
            .all_merged()
            .flat_map(|merged| merged.interop_class_supertypes(module))
            .map(|(class, supertypes)| {
                let supertypes = supertypes
                    .into_iter()
                    .filter_map(|supertype| Some(self.classifier(supertype)?.signature.clone()))
                    .collect();
                (class.clone(), supertypes)
            })
            .collect()
    }

    /// The package that serializes `identity`, after the file-private identity it may name.
    fn declaring_dependency(&self, identity: &KlibDependencyCallable) -> Option<&MergedPackage> {
        self.merged(declaring_package(&identity.declaration)?)
    }

    /// The published function with this exact module-qualified serialized identity and its
    /// authoritative namespace placement.
    /// This is a reverse identity join for dependency-body linking, not a namespace/name lookup.
    pub(super) fn dependency_function(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<(crate::libraries::CallablePlacement, &LoadedFunction)> {
        // A file-private intrinsic is published under the public identity its metadata declares.
        let identity = self
            .intrinsics
            .file_private_public_identity(identity)
            .unwrap_or(identity);
        self.declaring_dependency(identity)?
            .dependency_function(identity)
    }

    /// The class contract of `classifier`, the class a singleton edge dispatches to.
    pub(super) fn class_body_contract(
        &self,
        classifier: TypeName,
    ) -> Option<crate::libraries::KlibBodyClassContract> {
        let mut contract = self
            .declaring_merged(classifier)?
            .class_body_contract(classifier)?;
        contract.struct_type = self
            .declaring_merged(classifier)
            .and_then(|merged| merged.classifier(classifier))
            .and_then(|class| self.struct_type(class));
        contract.struct_layout = self
            .declaring_merged(classifier)
            .and_then(|merged| merged.classifier(classifier))
            .and_then(|class| self.struct_layout(class));
        Some(contract)
    }

    /// What the generated companion `class` of a Native interop struct initializes to, when its
    /// qualified `@CStruct.VarType` and the library's `CStructVar.Type` constructor say so.
    pub(super) fn struct_type(
        &self,
        class: &LoadedClassifier,
    ) -> Option<crate::libraries::CStructVarType> {
        let (size, align) = crate::libraries::c_struct_var_type(&class.shape.annotations)?;
        let supertype = crate::types::type_name(crate::libraries::STRUCT_TYPE);
        let declaring = self.declaring_merged(supertype)?.classifier(supertype)?;
        Some(crate::libraries::CStructVarType {
            size,
            align,
            super_constructor: KlibDependencyCallable {
                module: declaring.module.clone()?,
                declaration: crate::libraries::KlibDeclarationSignature::Public(
                    declaring.primary_constructor.clone()?,
                ),
            },
        })
    }

    /// The layout a C call passes the interop struct `class` by value by: the size its companion's
    /// qualified `@CStruct.VarType` states and every scalar its members hold at the offset their
    /// qualified `@CStruct.MemberAt` states, nested structs flattened. `None` for a struct this
    /// does not model: an array or bitfield member, an enum, or any member of another type.
    pub(super) fn struct_layout(
        &self,
        class: &LoadedClassifier,
    ) -> Option<crate::libraries::CStructLayout> {
        let (_, companion) = class.shape.companion_object.as_ref()?;
        let companion = self.declaring_merged(*companion)?.classifier(*companion)?;
        let (size, _align) = crate::libraries::c_struct_var_type(&companion.shape.annotations)?;
        let mut scalars = Vec::new();
        self.struct_scalars(class, 0, &mut scalars)?;
        Some(crate::libraries::CStructLayout {
            size: u32::try_from(size).ok()?,
            scalars: scalars.into_boxed_slice(),
        })
    }

    fn struct_scalars(
        &self,
        class: &LoadedClassifier,
        base: u32,
        scalars: &mut Vec<crate::libraries::CStructScalar>,
    ) -> Option<()> {
        for property in &class.properties {
            let offset = base.checked_add(u32::try_from(property.getter_member?.offset()).ok()?)?;
            let crate::metadata::semantic::KotlinType::Class { internal, .. } =
                &property.declaration.ty
            else {
                return None;
            };
            if let Some((size, float)) = c_scalar(internal) {
                scalars.push(crate::libraries::CStructScalar {
                    offset,
                    size,
                    float,
                });
                continue;
            }
            let name = crate::types::type_name(internal);
            let nested = self.declaring_merged(name)?.classifier(name)?;
            self.struct_scalars(nested, offset, scalars)?;
        }
        Some(())
    }

    /// The actual declaration container, joined by exact callable identity, not a classifier
    /// spelling recovered from its receiver. Associated declarations are not instance members.
    pub(super) fn dependency_declaring_class(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<(TypeName, &LoadedClassifier)> {
        self.declaring_dependency(identity)?
            .dependency_declaring_class(identity)
    }

    /// Whether the inventory holds a declaration serialized under exactly `identity`.
    pub(super) fn declares_dependency(&self, identity: &KlibDependencyCallable) -> bool {
        self.dependency_function(identity).is_some()
            || self.dependency_property(identity).is_some()
            || self.dependency_constructor(identity).is_some()
            || self.dependency_enum_member(identity).is_some()
    }

    /// The constructor serialized under exactly `identity`, with the class that declares it.
    pub(super) fn dependency_constructor(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<(
        TypeName,
        &LoadedClassifier,
        &super::classifier_signatures::LoadedConstructor,
    )> {
        self.declaring_dependency(identity)?
            .dependency_constructor(identity)
    }

    /// The one constructor published under `signature`, with the class that declares it.
    pub(super) fn sole_constructor(
        &self,
        signature: &KlibPublicIdSignature,
    ) -> Option<(
        TypeName,
        &LoadedClassifier,
        &super::classifier_signatures::LoadedConstructor,
    )> {
        self.merged(declaring_package(&KlibDeclarationSignature::Public(
            signature.clone(),
        ))?)?
        .sole_constructor(signature)
    }

    /// The enum class whose implicit `values`, `valueOf` or `entries` getter is serialized under
    /// exactly `identity`.
    pub(super) fn dependency_enum_member(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<(TypeName, &LoadedClassifier)> {
        self.declaring_dependency(identity)?
            .dependency_enum_member(identity)
    }

    /// The property whose getter or setter is serialized under exactly `identity`, at its
    /// placement, with the class that declares it as a member or companion-block member.
    pub(super) fn dependency_property(
        &self,
        identity: &KlibDependencyCallable,
    ) -> Option<(
        crate::libraries::CallablePlacement,
        &LoadedProperty,
        Option<&LoadedClassifier>,
    )> {
        self.declaring_dependency(identity)?
            .dependency_property(identity)
    }

    /// The top-level properties `package` declares under `name`, in library order.
    pub(super) fn properties<'a>(
        &'a self,
        package: TypeName,
        name: &'a str,
    ) -> impl Iterator<Item = &'a LoadedProperty> {
        self.merged(package)
            .into_iter()
            .flat_map(move |merged| merged.properties(package, name))
    }

    /// Every published top-level function with its package, in no particular order.
    #[cfg(test)]
    pub(super) fn all_functions(&self) -> impl Iterator<Item = (TypeName, &LoadedFunction)> {
        self.packages
            .all_merged()
            .flat_map(MergedPackage::all_functions)
    }

    /// Every published top-level property with its package, in no particular order.
    #[cfg(test)]
    pub(super) fn all_properties(&self) -> impl Iterator<Item = (TypeName, &LoadedProperty)> {
        self.packages
            .all_merged()
            .flat_map(MergedPackage::all_properties)
    }

    /// Every class `package` declares, with its identity, in no particular order.
    pub(super) fn classifiers_of(
        &self,
        package: &crate::metadata::id_signature::KlibNamePath,
    ) -> impl Iterator<Item = (TypeName, &LoadedClassifier)> {
        self.merged(loaded_packages::package_identity(package.segments()))
            .into_iter()
            .flat_map(MergedPackage::all_classifiers)
    }

    /// Every published class with its identity, in no particular order.
    #[cfg(test)]
    pub(super) fn all_classifiers(&self) -> impl Iterator<Item = (TypeName, &LoadedClassifier)> {
        self.packages
            .all_merged()
            .flat_map(MergedPackage::all_classifiers)
    }

    /// Every companion extension function with the classifier it is named through.
    #[cfg(test)]
    pub(super) fn all_companion_functions(
        &self,
    ) -> impl Iterator<Item = (TypeName, &CompanionExtension<Arc<LoadedFunction>>)> {
        self.packages
            .all_merged()
            .flat_map(MergedPackage::all_companion_functions)
    }

    /// Every companion extension property with the classifier it is named through.
    #[cfg(test)]
    pub(super) fn all_companion_properties(
        &self,
    ) -> impl Iterator<Item = (TypeName, &CompanionExtension<Arc<LoadedProperty>>)> {
        self.packages
            .all_merged()
            .flat_map(MergedPackage::all_companion_properties)
    }

    /// The published class with exactly this identity.
    pub(super) fn classifier(&self, identity: TypeName) -> Option<&LoadedClassifier> {
        self.declaring_merged(identity)?.classifier(identity)
    }

    /// The class with exactly this identity that no source names, because it is private or nested
    /// in a private class.
    #[cfg(test)]
    pub(super) fn hidden_classifier(&self, identity: TypeName) -> Option<&LoadedClassifier> {
        self.declaring_merged(identity)?
            .hidden_classifiers
            .get(&identity)
            .map(Arc::as_ref)
    }

    /// Whether `identity` is declared by a friend KLIB selected for this compilation.
    pub(super) fn classifier_is_friend(&self, identity: TypeName) -> bool {
        self.classifier(identity)
            .is_some_and(|classifier| classifier.internal_friend)
    }

    /// The type alias declared with exactly this qualified identity.
    pub(super) fn type_alias(&self, identity: TypeName) -> Option<&AliasExpansion> {
        self.declaring_merged(identity)?.type_alias(identity)
    }

    /// The companion extension functions `package` declares under `name`, each with the classifier
    /// it is named through.
    pub(super) fn companion_functions<'a>(
        &'a self,
        package: TypeName,
        name: &'a str,
    ) -> impl Iterator<Item = (TypeName, &'a CompanionExtension<Arc<LoadedFunction>>)> {
        self.merged(package)
            .into_iter()
            .flat_map(move |merged| merged.companion_functions(package, name))
    }

    /// The companion extension properties `package` declares under `name`, each with the
    /// classifier it is named through.
    pub(super) fn companion_properties<'a>(
        &'a self,
        package: TypeName,
        name: &'a str,
    ) -> impl Iterator<Item = (TypeName, &'a CompanionExtension<Arc<LoadedProperty>>)> {
        self.merged(package)
            .into_iter()
            .flat_map(move |merged| merged.companion_properties(package, name))
    }
}

/// Declare `segments` as a package, and each package enclosing it as a namespace.
fn declare_package(namespaces: &mut HashSet<TypeName>, segments: &[String]) {
    segments.iter().fold(TypeName::ROOT, |parent, segment| {
        let package = type_name_child(parent, segment);
        namespaces.insert(package);
        package
    });
}

/// The width and floating-point-ness of the Kotlin class a C scalar or pointer member is bound as.
fn c_scalar(internal: &str) -> Option<(u32, bool)> {
    Some(match internal {
        "kotlin/Byte" | "kotlin/UByte" => (1, false),
        "kotlin/Short" | "kotlin/UShort" => (2, false),
        "kotlin/Int" | "kotlin/UInt" => (4, false),
        "kotlin/Long" | "kotlin/ULong" | "kotlinx/cinterop/CPointer" => (8, false),
        "kotlin/Float" => (4, true),
        "kotlin/Double" => (8, true),
        _ => return None,
    })
}
