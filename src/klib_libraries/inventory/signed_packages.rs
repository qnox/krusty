//! The signed declarations of one archive's package fragments.
//!
//! Signing reads the fragments and authority of one archive. A package's compiled function entries
//! are paired across its fragments, then each fragment publishes its declaration and parameter
//! identities, target intrinsic facts and direct C authority in archive order. Every compilation
//! that includes the archive shares that signing.

use std::sync::Arc;

use crate::fx_hash::{HashMap, HashSet};
use crate::libraries::{declared_type_alias, AliasExpansion};
use crate::metadata::id_signature::KlibPublicIdSignature;
use crate::types::{type_name_child, TypeName, Visibility};

use super::super::classifier_signatures::{sign_package_classes, ClassOrigin, SignedClassifier};
use super::super::compiled_entries::CompiledEntry;
use super::super::declaration_signatures::{
    pair_package_functions, sign_package_function, sign_package_property, KlibLibraryError,
    SignedFunction, SignedProperty,
};
use super::super::target_intrinsics::TargetIntrinsicPlatform;
use super::ArchivePackageInput;

/// The exact signatures a module has published so far; a repeat is a duplicate of a declaration
/// already published and is skipped. Split package fragments of one module share one set.
pub(in super::super) type DeclaredSignatures = HashSet<(Option<String>, KlibPublicIdSignature)>;

/// A top-level function and whether its module already published its signature. A duplicate stays
/// visible to intrinsic facts, but is published only when the compiler owns it.
#[derive(Clone)]
pub(super) struct SignedPackageFunction {
    pub(super) function: Arc<SignedFunction>,
    pub(super) duplicate: bool,
}

/// One package fragment, signed.
#[derive(Clone)]
pub(in super::super) struct SignedPackage {
    pub(super) segments: Vec<String>,
    pub(super) internal_friend: bool,
    pub(super) intrinsic_platform: Option<TargetIntrinsicPlatform>,
    pub(super) type_aliases: Vec<AliasExpansion>,
    /// Private externals and operations, which name nothing in their package.
    pub(super) private_externals: Vec<Arc<SignedFunction>>,
    pub(super) functions: Vec<SignedPackageFunction>,
    pub(super) properties: Vec<Arc<SignedProperty>>,
    pub(super) classes: Vec<(TypeName, Arc<SignedClassifier>)>,
}

/// The identity of the package with these segments.
pub(super) fn package_identity(segments: &[String]) -> TypeName {
    segments.iter().fold(TypeName::ROOT, |parent, segment| {
        type_name_child(parent, segment)
    })
}

/// Sign `packages` in order, skipping what `declared` already holds and recording what they
/// publish.
pub(in super::super) fn sign_packages(
    packages: Vec<ArchivePackageInput>,
    declared: &mut DeclaredSignatures,
) -> Result<Vec<SignedPackage>, KlibLibraryError> {
    let compiled_entries = pair_top_level_functions(&packages)?;
    packages
        .into_iter()
        .zip(compiled_entries)
        .map(|(package, entries)| sign_package(package, entries, declared))
        .collect()
}

/// One archive can split the declarations of a package over several metadata fragments.
/// Those fragments share ownership of the package's serialized IR entries.
fn pair_top_level_functions(
    fragments: &[ArchivePackageInput],
) -> Result<Vec<Vec<Option<CompiledEntry>>>, KlibLibraryError> {
    let mut group_by_package = HashMap::default();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (index, fragment) in fragments.iter().enumerate() {
        let group = *group_by_package
            .entry((fragment.module.as_deref(), fragment.segments.as_slice()))
            .or_insert_with(|| {
                groups.push(Vec::new());
                groups.len() - 1
            });
        groups[group].push(index);
    }

    let mut by_fragment = fragments.iter().map(|_| Vec::new()).collect::<Vec<_>>();
    for indexes in groups {
        let first = &fragments[indexes[0]];
        let (owners, functions): (Vec<_>, Vec<_>) = indexes
            .into_iter()
            .flat_map(|index| {
                fragments[index]
                    .package
                    .functions
                    .iter()
                    .filter(|function| function.visibility != Visibility::Private)
                    .map(move |function| (index, function))
            })
            .unzip();
        let compiled = pair_package_functions(
            &first.segments,
            first.native_interop_library,
            &functions,
            &first.compiled,
        )?;
        for (index, entry) in owners.into_iter().zip(compiled) {
            by_fragment[index].push(entry);
        }
    }
    Ok(by_fragment)
}

fn sign_package(
    input: ArchivePackageInput,
    entries: Vec<Option<CompiledEntry>>,
    declared: &mut DeclaredSignatures,
) -> Result<SignedPackage, KlibLibraryError> {
    let ArchivePackageInput {
        segments,
        package,
        compiler_builtin_owner,
        internal_friend,
        module,
        intrinsic_platform,
        native_interop_library,
        compiled,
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
        let signed = authenticated_function(
            &segments,
            function,
            None,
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
        if signed.declaration.is_external || signed.target_intrinsic.is_some() {
            private_externals.push(Arc::new(signed));
        }
    }
    let authority = AuthorityOf {
        internal_friend,
        compiler_builtin_owner,
        module: module.as_deref(),
        intrinsic_platform,
        native_interop_library,
    };
    let mut signed_functions = Vec::new();
    for (function, entry) in functions.into_iter().zip(entries) {
        let function = authenticated_function(
            &segments,
            function,
            entry,
            crate::libraries::CallablePlacement::Package(identity),
            &authority,
        )?;
        let duplicate = !declared.insert((module.clone(), function.signature.clone()));
        signed_functions.push(SignedPackageFunction {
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
        let mut signed = sign_package_property(
            &segments,
            property,
            internal_friend,
            module.as_deref(),
            native_interop_library,
            &compiled,
        )?;
        signed.compiler_builtin_owner = compiler_builtin_owner;
        if declared.insert((module.clone(), signed.signature.clone())) {
            properties.push(Arc::new(signed));
        }
    }
    let mut classes = sign_package_classes(
        &segments,
        package.classes,
        declared,
        internal_friend,
        compiler_builtin_owner,
        ClassOrigin {
            module: module.as_deref(),
            native_interop_library,
            compiled: &compiled,
        },
    )?;
    for (classifier, signed) in &mut classes {
        let member = crate::libraries::CallablePlacement::Member {
            owner: *classifier,
            owner_is_interface: signed.shape.is_interface(),
        };
        for function in &mut signed.functions {
            authenticate_in_place(&segments, function, member, &authority)?;
        }
        let associated = crate::libraries::CallablePlacement::Associated {
            classifier: *classifier,
            declaration_owner: crate::types::SemanticCallableOwner::Classifier(*classifier),
            access_owner: Some(*classifier),
        };
        for function in &mut signed.associated_functions {
            authenticate_in_place(&segments, function, associated, &authority)?;
        }
    }
    let classes = classes
        .into_iter()
        .map(|(classifier, signed)| (classifier, Arc::new(signed)))
        .collect();
    Ok(SignedPackage {
        segments,
        internal_friend,
        intrinsic_platform,
        type_aliases,
        private_externals,
        functions: signed_functions,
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
    compiled: Option<CompiledEntry>,
    placement: crate::libraries::CallablePlacement,
    authority: &AuthorityOf<'_>,
) -> Result<SignedFunction, KlibLibraryError> {
    let mut signed = sign_package_function(
        segments,
        function,
        authority.internal_friend,
        authority.module,
        authority.native_interop_library,
        compiled,
    )?;
    signed.compiler_builtin_owner = authority.compiler_builtin_owner;
    authenticate_in_place(segments, &mut signed, placement, authority)?;
    Ok(signed)
}

/// Attach the direct C target and target intrinsic the archive's authority proves for `function`
/// at `placement`.
fn authenticate_in_place(
    segments: &[String],
    function: &mut SignedFunction,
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
