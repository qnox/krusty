//! Optional serialized dependency-body capability of a semantic platform.
//!
//! KLIB providers keep the body graph beside the intrinsic declarations authenticated from the
//! same compilation inputs. Generic compiler orchestration consumes this joined view without
//! downcasting a provider or reopening target artifacts.

use std::path::PathBuf;

/// Compilation-assigned authority of one archive in the dependency-body producer graph.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) enum DependencyBodyProviderRole {
    Dependency,
    Friend,
    PlatformNative,
    PlatformWasm,
    PlatformPlain,
}

/// One exact KLIB archive participating in the dependency-body producer graph.
///
/// `role` is assigned by compilation input assembly, not read from the manifest. The canonical
/// path makes two spellings of the same selected archive one identity; the content fingerprint
/// distinguishes an archive rebuilt at that path, and the version stamps retain the toolchain
/// identity in the explicit contract. Metadata-only archives are included because their producer
/// edges can change which body provider is reachable.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub(crate) struct DependencyBodyProviderSnapshot {
    archive: PathBuf,
    unique_name: String,
    abi_version: Option<String>,
    compiler_version: Option<String>,
    metadata_version: Option<String>,
    content_fingerprint: [u8; 32],
    role: DependencyBodyProviderRole,
}

impl DependencyBodyProviderSnapshot {
    pub(crate) fn new(
        archive: PathBuf,
        unique_name: &str,
        abi_version: Option<&str>,
        compiler_version: Option<&str>,
        metadata_version: Option<&str>,
        content_fingerprint: [u8; 32],
        role: DependencyBodyProviderRole,
    ) -> Self {
        Self {
            archive,
            unique_name: unique_name.to_owned(),
            abi_version: abi_version.map(str::to_owned),
            compiler_version: compiler_version.map(str::to_owned),
            metadata_version: metadata_version.map(str::to_owned),
            content_fingerprint,
            role,
        }
    }
}

/// The exact provider inputs from which one target session may retain dependency support.
///
/// Manifest-order-independent graphs canonicalize the archives reachable from the stdlib.
/// Whole-program links record the program's order because it determines the prevailing provider.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DependencyBodySnapshot {
    providers: Box<[DependencyBodyProviderSnapshot]>,
    whole_program_link: Option<crate::klib_libraries::KlibSignatureLink>,
}

impl DependencyBodySnapshot {
    pub(crate) fn new(mut providers: Vec<DependencyBodyProviderSnapshot>) -> Self {
        providers.sort_unstable();
        Self {
            providers: providers.into_boxed_slice(),
            whole_program_link: None,
        }
    }

    pub(crate) fn for_whole_program(
        providers: Vec<DependencyBodyProviderSnapshot>,
        link: crate::klib_libraries::KlibSignatureLink,
    ) -> Self {
        Self {
            providers: providers.into_boxed_slice(),
            whole_program_link: Some(link),
        }
    }
}

/// Exact KLIB bodies and compiler-owned declarations selected for one compilation.
#[derive(Clone, Copy)]
pub struct DependencyBodyFacts<'a> {
    bodies: &'a crate::klib_libraries::KlibDeclarationBodies,
    inline_bodies: &'a crate::klib_libraries::KlibDeclarationBodies,
    references: &'a crate::klib_libraries::KlibReferenceBindings,
    intrinsics: &'a crate::klib_libraries::KlibIntrinsicFacts,
    snapshot: Option<&'a DependencyBodySnapshot>,
}

impl<'a> DependencyBodyFacts<'a> {
    pub(crate) fn new(
        bodies: &'a crate::klib_libraries::KlibDeclarationBodies,
        inline_bodies: &'a crate::klib_libraries::KlibDeclarationBodies,
        references: &'a crate::klib_libraries::KlibReferenceBindings,
        intrinsics: &'a crate::klib_libraries::KlibIntrinsicFacts,
        snapshot: Option<&'a DependencyBodySnapshot>,
    ) -> Self {
        Self {
            bodies,
            inline_bodies,
            references,
            intrinsics,
            snapshot,
        }
    }

    pub(crate) fn bodies(self) -> &'a crate::klib_libraries::KlibDeclarationBodies {
        self.bodies
    }

    /// The prepared-inline copies, the only bodies a call of an inline function expands from.
    pub(crate) fn inline_bodies(self) -> &'a crate::klib_libraries::KlibDeclarationBodies {
        self.inline_bodies
    }

    pub(crate) fn first_stage_inline_source(
        self,
        identity: &super::KlibDependencyCallable,
    ) -> Option<(
        &'a crate::klib_libraries::KlibDeclarationBodies,
        crate::metadata::klib_ir::tree::KlibIrFileEntry,
    )> {
        use crate::metadata::klib_ir::KlibIrSignature;
        let (_, declaration) = self.bodies.function(identity)?;
        if declaration.constructor
            || declaration.base.flags & crate::metadata::function_flags::IS_INLINE == 0
            || declaration.base.annotations.iter().any(|annotation| {
                matches!(
                    &annotation.access.symbol.signature,
                    KlibIrSignature::Public(signature)
                        if signature.package().segments() == ["kotlin", "internal"]
                            && signature.declaration().segments() == ["DoNotInlineOnFirstStage", "<init>"]
                )
            })
        {
            return None;
        }
        let source = self
            .inline_bodies
            .inline_source_file(identity)
            .or_else(|| self.bodies.inline_source_file(identity))?;
        Some((self.inline_bodies, source.clone()))
    }

    pub(crate) fn references(self) -> &'a crate::klib_libraries::KlibReferenceBindings {
        self.references
    }

    pub(crate) fn intrinsics(self) -> &'a crate::klib_libraries::KlibIntrinsicFacts {
        self.intrinsics
    }

    pub(crate) fn snapshot(self) -> Option<&'a DependencyBodySnapshot> {
        self.snapshot
    }
}
