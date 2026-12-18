//! The loaded declarations of one archive's package fragments.
//!
//! Loading a fragment (the declaration identities, the parameter identities, the target intrinsic
//! and direct C authority) reads only that fragment and the authority its archive was given, never
//! another archive. The result is therefore a function of the archive's generation and role, so the
//! inputs of every compilation that includes the archive share one loading, and the inventory of
//! an input set is the cheap merge of its archives' loaded fragments.

use std::sync::Arc;

use crate::fx_hash::HashSet;
use crate::libraries::{declared_type_alias, AliasExpansion};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::types::{type_name_child, TypeName, Visibility};

use super::super::classifier_signatures::{load_package_classes, LoadedClassifier};
use super::super::declaration_signatures::{
    load_package_function, load_package_property, KlibLibraryError, LoadedFunction, LoadedProperty,
};
use super::super::target_intrinsics::TargetIntrinsicPlatform;
use super::ArchivePackageInput;

/// The exact signatures a module has published so far; a repeat is a duplicate of a declaration
/// already published and is skipped. Split package fragments of one module share one set.
pub(in super::super) type DeclaredSignatures = HashSet<(Option<String>, KlibPublicIdSignature)>;

/// A top-level function and whether its module already published its signature. A duplicate stays
/// visible to intrinsic facts, but is published only when the compiler owns it.
#[derive(Clone)]
pub(super) struct LoadedPackageFunction {
    pub(super) function: Arc<LoadedFunction>,
    pub(super) duplicate: bool,
}

/// One package fragment, loaded.
#[derive(Clone)]
pub(in super::super) struct LoadedPackage {
    pub(super) segments: Vec<String>,
    pub(super) internal_friend: bool,
    pub(super) type_aliases: Vec<AliasExpansion>,
    /// Private externals and operations, which name nothing in their package.
    pub(super) private_externals: Vec<Arc<LoadedFunction>>,
    pub(super) functions: Vec<LoadedPackageFunction>,
    pub(super) properties: Vec<Arc<LoadedProperty>>,
    pub(super) classes: Vec<(TypeName, Arc<LoadedClassifier>)>,
}

/// The identity of the package with these segments.
pub(super) fn package_identity(segments: &[String]) -> TypeName {
    segments.iter().fold(TypeName::ROOT, |parent, segment| {
        type_name_child(parent, segment)
    })
}

/// Load `packages` in order, skipping what `declared` already holds and recording what they
/// publish.
pub(in super::super) fn load_packages(
    packages: Vec<ArchivePackageInput>,
    declared: &mut DeclaredSignatures,
) -> Result<Vec<LoadedPackage>, KlibLibraryError> {
    packages
        .into_iter()
        .map(|package| load_package(package, declared))
        .collect()
}

fn load_package(
    input: ArchivePackageInput,
    declared: &mut DeclaredSignatures,
) -> Result<LoadedPackage, KlibLibraryError> {
    let ArchivePackageInput {
        segments,
        package,
        compiler_builtin_owner,
        internal_friend,
        module,
        intrinsic_platform,
        native_interop_library,
    } = input;
    let identity = package_identity(&segments);
    let mut type_aliases = Vec::new();
    for alias in package
        .type_aliases
        .into_iter()
        .filter(|alias| alias.visibility != Visibility::Private)
    {
        type_aliases.push(
            declared_type_alias(identity, &alias, &Default::default()).map_err(|error| {
                super::super::declaration_signatures::unsignable(&segments, &alias.name, error)
            })?,
        );
    }
    // A private top-level function is visible only inside its own file. Its library serializes it
    // under a file-local identity, unless it is external.
    let (private, functions): (Vec<_>, Vec<_>) = package
        .functions
        .into_iter()
        .partition(|function| function.visibility == Visibility::Private);
    let mut private_externals = Vec::new();
    for function in private.into_iter().filter(|function| {
        function.is_external
            || (intrinsic_platform == Some(TargetIntrinsicPlatform::Wasm)
                && super::super::target_intrinsics::is_wasm_operation(function))
    }) {
        let loaded = authenticated_function(
            &segments,
            function,
            crate::libraries::CallablePlacement::Package(identity),
            &AuthorityOf {
                internal_friend,
                compiler_builtin_owner,
                module: module.as_deref(),
                intrinsic_platform,
                native_interop_library,
            },
        )?;
        // A private function with a body is published only as the compiler operation its stdlib
        // spells it as; body linking reaches it by its file-local identity.
        if loaded.declaration.is_external || loaded.target_intrinsic.is_some() {
            private_externals.push(Arc::new(loaded));
        }
    }
    let authority = AuthorityOf {
        internal_friend,
        compiler_builtin_owner,
        module: module.as_deref(),
        intrinsic_platform,
        native_interop_library,
    };
    let mut loaded_functions = Vec::new();
    for function in functions {
        let function = authenticated_function(
            &segments,
            function,
            crate::libraries::CallablePlacement::Package(identity),
            &authority,
        )?;
        let duplicate = !declared.insert((module.clone(), function.signature.clone()));
        loaded_functions.push(LoadedPackageFunction {
            function: Arc::new(function),
            duplicate,
        });
    }
    let mut properties = Vec::new();
    for property in package
        .properties
        .into_iter()
        // As for functions, a private top-level property has a file-local identity.
        .filter(|property| property.visibility != Visibility::Private)
    {
        let mut loaded = load_package_property(
            &segments,
            property,
            internal_friend,
            module.as_deref(),
            native_interop_library,
        )?;
        loaded.compiler_builtin_owner = compiler_builtin_owner;
        if declared.insert((module.clone(), loaded.signature.clone())) {
            properties.push(Arc::new(loaded));
        }
    }
    let mut classes = load_package_classes(
        &segments,
        package.classes,
        declared,
        internal_friend,
        compiler_builtin_owner,
        module.as_deref(),
        native_interop_library,
    )?;
    for (classifier, loaded) in &mut classes {
        let member = crate::libraries::CallablePlacement::Member {
            owner: *classifier,
            owner_is_interface: loaded.shape.is_interface(),
        };
        for function in loaded
            .functions
            .iter_mut()
            .chain(&mut loaded.private_externals)
        {
            authenticate_in_place(&segments, function, member, &authority)?;
        }
        let associated = crate::libraries::CallablePlacement::Associated {
            classifier: *classifier,
            declaration_owner: crate::types::SemanticCallableOwner::Classifier(*classifier),
            access_owner: Some(*classifier),
        };
        for function in &mut loaded.associated_functions {
            authenticate_in_place(&segments, function, associated, &authority)?;
        }
    }
    let classes = classes
        .into_iter()
        .map(|(classifier, loaded)| (classifier, Arc::new(loaded)))
        .collect();
    Ok(LoadedPackage {
        segments,
        internal_friend,
        type_aliases,
        private_externals,
        functions: loaded_functions,
        properties,
        classes,
    })
}

/// What the archive that declares a fragment is allowed to claim.
struct AuthorityOf<'a> {
    internal_friend: bool,
    compiler_builtin_owner: bool,
    module: Option<&'a str>,
    intrinsic_platform: Option<TargetIntrinsicPlatform>,
    native_interop_library: bool,
}

fn authenticated_function(
    segments: &[String],
    function: crate::metadata::semantic::KotlinFunction,
    placement: crate::libraries::CallablePlacement,
    authority: &AuthorityOf<'_>,
) -> Result<LoadedFunction, KlibLibraryError> {
    let mut loaded = load_package_function(
        segments,
        function,
        authority.internal_friend,
        authority.module,
        authority.native_interop_library,
    )?;
    loaded.compiler_builtin_owner = authority.compiler_builtin_owner;
    authenticate_in_place(segments, &mut loaded, placement, authority)?;
    Ok(loaded)
}

/// Attach the direct C target and target intrinsic the archive's authority proves for `function`
/// at `placement`.
fn authenticate_in_place(
    segments: &[String],
    function: &mut LoadedFunction,
    placement: crate::libraries::CallablePlacement,
    authority: &AuthorityOf<'_>,
) -> Result<(), KlibLibraryError> {
    function.direct_c_function = super::super::direct_c_calls::authenticate(
        segments,
        authority.native_interop_library,
        placement,
        &function.declaration,
    )?;
    function.target_intrinsic = super::super::target_intrinsics::authenticate(
        authority.intrinsic_platform,
        placement,
        &function.declaration,
    );
    function.direct_c_function = super::super::direct_c_calls::runtime_entry_unless_realized(
        authority.intrinsic_platform,
        &function.declaration,
        function.direct_c_function.take(),
        function.target_intrinsic.is_some(),
    );
    Ok(())
}
