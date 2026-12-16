//! Reading the provider's declarations out of the KLIB containers a compilation selects.
//!
//! The compilation assigns the selected platform stdlib its trusted input role. A manifest is
//! self-authored archive data and cannot grant or revoke that role. A library that cannot be opened
//! or decoded rejects the whole set here instead of surfacing later as an unresolved reference.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::klib::{KlibArchive, KlibError, KlibManifest};
use crate::metadata::semantic::{parse_package_fragment_checked, PackageFragmentDecodeError};

use super::compiled_entries::CompiledEntries;
use super::inventory::{ArchivePackageInput, PackageInventory};
use super::parameter_defaults::ParameterDefaults;
use super::{
    KlibBodyLibrary, KlibDeclarationBodies, KlibDeclarationBodiesError, KlibLibraries,
    KlibLibraryError,
};
use crate::metadata::klib_ir::KlibIrDecodeError;
use crate::metadata::klib_ir::KlibIrSignature;

/// One compiler input KLIB and the authority the compilation assigned to it.
#[derive(Clone)]
pub struct KlibLibraryInput {
    path: PathBuf,
    role: KlibLibraryRole,
    archive_bytes: Option<Arc<[u8]>>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum KlibLibraryRole {
    Dependency,
    Friend,
    PlatformStdlib(KlibStdlibSemantics),
}

impl KlibLibraryRole {
    const fn snapshot_role(self) -> crate::libraries::DependencyBodyProviderRole {
        match self {
            Self::Dependency => crate::libraries::DependencyBodyProviderRole::Dependency,
            Self::Friend => crate::libraries::DependencyBodyProviderRole::Friend,
            Self::PlatformStdlib(KlibStdlibSemantics::Native) => {
                crate::libraries::DependencyBodyProviderRole::PlatformNative
            }
            Self::PlatformStdlib(KlibStdlibSemantics::Wasm) => {
                crate::libraries::DependencyBodyProviderRole::PlatformWasm
            }
            Self::PlatformStdlib(KlibStdlibSemantics::Plain) => {
                crate::libraries::DependencyBodyProviderRole::PlatformPlain
            }
        }
    }
}

/// Compiler-owned semantics carried by the selected platform stdlib KLIB.
///
/// This is deliberately a KLIB input fact rather than a compilation target. Input assembly owns
/// the mapping from its target to one of these closed semantic families; the provider therefore
/// remains reusable without depending on target selection or admitting a non-KLIB target.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum KlibStdlibSemantics {
    /// Kotlin/Native compiler-owned declarations.
    Native,
    /// Kotlin/Wasm compiler-owned declarations.
    Wasm,
    /// A KLIB platform stdlib with no compiler-owned intrinsic declarations realized here.
    Plain,
}

impl KlibLibraryInput {
    /// An ordinary dependency, never authoritative for compiler-owned declarations.
    pub fn dependency(path: PathBuf) -> Self {
        Self {
            path,
            role: KlibLibraryRole::Dependency,
            archive_bytes: None,
        }
    }

    /// A dependency whose internal declarations are visible to this compilation.
    pub fn friend(path: PathBuf) -> Self {
        Self {
            path,
            role: KlibLibraryRole::Friend,
            archive_bytes: None,
        }
    }

    /// The exact platform stdlib selected by compilation input assembly.
    pub fn platform_stdlib(path: PathBuf, semantics: KlibStdlibSemantics) -> Self {
        Self {
            path,
            role: KlibLibraryRole::PlatformStdlib(semantics),
            archive_bytes: None,
        }
    }

    /// Read an immutable archive snapshot supplied by an embedder instead of opening a file.
    /// The input path remains its label in diagnostics.
    pub fn with_archive_bytes(mut self, bytes: Arc<[u8]>) -> Self {
        self.archive_bytes = Some(bytes);
        self
    }

    /// The manifest of the archive selected by this input.
    pub fn manifest(&self) -> Result<KlibManifest, KlibError> {
        self.open_archive(false)?.manifest()
    }

    fn open_archive(&self, native_imports: bool) -> Result<KlibArchive, KlibError> {
        if let Some(bytes) = &self.archive_bytes {
            KlibArchive::open_bytes(&self.path, bytes.clone(), native_imports)
        } else if native_imports {
            KlibArchive::open_with_native_imports(&self.path)
        } else {
            KlibArchive::open(&self.path)
        }
    }

    /// The archive this input names.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The same input, in the same role, read from the archive at `path` instead: a library input
    /// assembly substitutes for the one selected.
    pub fn substituted(&self, path: PathBuf) -> Self {
        Self {
            path,
            role: self.role,
            archive_bytes: None,
        }
    }
}

/// One opened input before module authority selects the records visible to this compilation.
struct LibraryRecord<'a> {
    input: &'a KlibLibraryInput,
    module: String,
    archive: KlibArchive,
    compiler_builtin_owner: bool,
    internal_friend: bool,
    intrinsic_platform: Option<super::target_intrinsics::TargetIntrinsicPlatform>,
    /// The producer-declared Native interop signature family. Unlike platform-stdlib authority,
    /// this is archive format data: it affects every serialized declaration's IdSignature.
    native_interop_library: bool,
}

/// The exact opened KLIB records selected by one compilation input assembly.
///
/// Target-specific input assembly may derive backend facts from these same archives before
/// [`into_libraries`](Self::into_libraries) publishes their declarations. It must not reopen the
/// paths: every consumed channel is frozen by [`KlibArchive::open`], and the final publication
/// guard proves that the selected paths still name that generation.
pub struct OpenedKlibLibraries<'a> {
    records: Vec<LibraryRecord<'a>>,
    platform_module: Option<String>,
    /// Every input's path and manifest module, including a dependency the designated platform
    /// archive replaced because it names the same module.
    input_modules: Vec<(PathBuf, String)>,
    /// How the program links a signature several of these libraries serialize.
    signature_link: super::KlibSignatureLink,
}

/// Why the selected libraries could not be published.
#[derive(Debug)]
pub enum KlibLibrariesOpenError {
    /// Compilation input assembly designated more than one archive as the platform stdlib.
    MultiplePlatformStdlibs { first: PathBuf, second: PathBuf },
    /// The container itself is unreadable.
    Archive(KlibError),
    /// A metadata fragment of `library` does not decode.
    Fragment {
        library: PathBuf,
        entry: String,
        error: PackageFragmentDecodeError,
    },
    /// The IR declarations of `library` do not decode.
    Declarations {
        library: PathBuf,
        error: KlibIrDecodeError,
    },
    /// A decoded declaration cannot be signed.
    Declaration(KlibLibraryError),
    /// The selected archives cannot be indexed as one exact module-qualified body graph.
    Bodies(KlibDeclarationBodiesError),
    /// A selected KLIB has no stable module identity for cross-archive joins.
    MissingUniqueName { library: PathBuf },
    /// A selected KLIB's consumed channels changed after this open froze and decoded them.
    ChangedDuringOpen { library: PathBuf },
    /// A replacement platform library's list of the declarations only the library it replaces
    /// declares is malformed.
    StockOnlySignatures { library: PathBuf, detail: String },
}

impl std::fmt::Display for KlibLibrariesOpenError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MultiplePlatformStdlibs { first, second } => write!(
                formatter,
                "multiple platform stdlib KLIB inputs: {} and {}",
                first.display(),
                second.display()
            ),
            Self::Archive(error) => error.fmt(formatter),
            Self::Fragment {
                library,
                entry,
                error,
            } => write!(
                formatter,
                "cannot decode KLIB metadata fragment {entry} of {}: {error}",
                library.display()
            ),
            Self::Declarations { library, error } => write!(
                formatter,
                "cannot decode the KLIB IR declarations of {}: {error}",
                library.display()
            ),
            Self::Declaration(error) => error.fmt(formatter),
            Self::Bodies(error) => error.fmt(formatter),
            Self::MissingUniqueName { library } => write!(
                formatter,
                "KLIB {} has no manifest unique_name",
                library.display()
            ),
            Self::StockOnlySignatures { library, detail } => {
                write!(formatter, "KLIB {}: {detail}", library.display())
            }
            Self::ChangedDuringOpen { library } => write!(
                formatter,
                "KLIB {} changed while its declarations, bodies, and backend facts were being opened",
                library.display()
            ),
        }
    }
}

impl std::error::Error for KlibLibrariesOpenError {}

impl KlibLibraries {
    /// Publish every package fragment of the typed KLIB inputs, zipped or unpacked.
    pub fn open(libraries: &[KlibLibraryInput]) -> Result<Self, KlibLibrariesOpenError> {
        OpenedKlibLibraries::open(libraries)?.into_libraries()
    }

    /// [`Self::open`] for a program that links each signature several of its libraries serialize
    /// by `link`, its libraries in the order the program lists them.
    pub fn open_linked(
        libraries: &[KlibLibraryInput],
        link: super::KlibSignatureLink,
    ) -> Result<Self, KlibLibrariesOpenError> {
        OpenedKlibLibraries::open(libraries)?
            .linking_signatures(link)
            .into_libraries()
    }
}

impl<'a> OpenedKlibLibraries<'a> {
    /// Open and select the typed inputs once, before any semantic or backend facts are published.
    pub(crate) fn open(libraries: &'a [KlibLibraryInput]) -> Result<Self, KlibLibrariesOpenError> {
        Self::open_snapshot(libraries, false)
    }

    /// Open Native inputs with their target import channels in the same immutable snapshot.
    pub fn open_native(libraries: &'a [KlibLibraryInput]) -> Result<Self, KlibLibrariesOpenError> {
        Self::open_snapshot(libraries, true)
    }

    fn open_snapshot(
        libraries: &'a [KlibLibraryInput],
        native_imports: bool,
    ) -> Result<Self, KlibLibrariesOpenError> {
        let mut platform_stdlib = None;
        for input in libraries {
            let KlibLibraryRole::PlatformStdlib(_) = input.role else {
                continue;
            };
            if let Some(first) = platform_stdlib {
                return Err(KlibLibrariesOpenError::MultiplePlatformStdlibs {
                    first,
                    second: input.path.clone(),
                });
            }
            platform_stdlib = Some(input.path.clone());
        }
        let mut records = Vec::with_capacity(libraries.len());
        for input in libraries {
            let library = &input.path;
            let archive = input
                .open_archive(native_imports)
                .map_err(KlibLibrariesOpenError::Archive)?;
            let manifest = archive
                .manifest()
                .map_err(KlibLibrariesOpenError::Archive)?;
            let module = manifest.unique_name().map(str::to_owned).ok_or_else(|| {
                KlibLibrariesOpenError::MissingUniqueName {
                    library: library.to_path_buf(),
                }
            })?;
            // Authority comes from compilation input assembly, which selected this exact archive
            // as the platform stdlib. Manifests are self-authored dependency data: Native, JS and
            // Wasm also stamp different values, so neither `unique_name` nor `builtins_platform`
            // can grant or revoke the compiler-owned role.
            let intrinsic_platform = match input.role {
                KlibLibraryRole::PlatformStdlib(semantics) => semantics.intrinsic_platform(),
                KlibLibraryRole::Dependency | KlibLibraryRole::Friend => None,
            };
            let compiler_builtin_owner = matches!(input.role, KlibLibraryRole::PlatformStdlib(_));
            let internal_friend = matches!(input.role, KlibLibraryRole::Friend);
            let native_interop_library = manifest.get("interop") == Some("true");
            records.push(LibraryRecord {
                input,
                module,
                archive,
                compiler_builtin_owner,
                internal_friend,
                intrinsic_platform,
                native_interop_library,
            });
        }
        let platform_module = records
            .iter()
            .find(|record| matches!(record.input.role, KlibLibraryRole::PlatformStdlib(_)))
            .map(|record| record.module.clone());
        // Select archive authority once, before any declaration, default, intrinsic, body, or
        // snapshot channel is published. The compilation-designated platform archive owns its
        // manifest module identity; a dependency or friend cannot contribute another facet of
        // that module merely because it appears before or after the platform input.
        let input_modules = records
            .iter()
            .map(|record| (record.input.path.clone(), record.module.clone()))
            .collect();
        let records = records
            .into_iter()
            .filter(|record| {
                platform_module.as_deref() != Some(record.module.as_str())
                    || matches!(record.input.role, KlibLibraryRole::PlatformStdlib(_))
            })
            .collect::<Vec<_>>();
        Ok(Self {
            records,
            platform_module,
            input_modules,
            signature_link: super::KlibSignatureLink::default(),
        })
    }

    /// These libraries, for a program that links a signature several of them serialize as `link`
    /// says.
    pub fn linking_signatures(mut self, link: super::KlibSignatureLink) -> Self {
        self.signature_link = link;
        self
    }

    /// Every input's path and manifest module, including a dependency the designated platform
    /// archive replaced because it names the same module.
    pub fn input_modules(&self) -> impl Iterator<Item = (&Path, &str)> {
        self.input_modules
            .iter()
            .map(|(path, module)| (path.as_path(), module.as_str()))
    }

    /// The selected archive paths and their frozen contents, in compiler input order.
    pub fn archives(&self) -> impl Iterator<Item = (&Path, &KlibArchive)> {
        self.records
            .iter()
            .map(|record| (record.input.path.as_path(), &record.archive))
    }

    /// Decode and publish the common KLIB provider from these exact opened records.
    ///
    /// The declarations, bodies and reference bindings are a function of the archives' content and
    /// the roles this input assembly gave them, so every open of the same input set shares one
    /// build. Only the identities and lookups a compilation interns are its own.
    pub fn into_libraries(self) -> Result<KlibLibraries, KlibLibrariesOpenError> {
        let key = self.shared_key()?;
        let weight = super::resident_budget::retained_bytes(
            self.records
                .iter()
                .map(|record| record.archive.semantic_bytes())
                .sum(),
        );
        let parts = super::shared_libraries::SharedLibraries::process().get_or_build(
            key,
            weight,
            || self.build_shared_parts(),
        )?;
        // Before publishing those facts, prove that the selected paths still name the generation
        // they were built from. A later module makes the same check independently and the
        // session snapshot joins the two fingerprints.
        for record in &self.records {
            validate_current_generation(record)?;
        }
        Ok(KlibLibraries::from_shared(&parts))
    }

    /// The identity of everything [`build_shared_parts`](Self::build_shared_parts) reads: each
    /// archive's exact generation and role, and how the inputs link.
    fn shared_key(
        &self,
    ) -> Result<super::shared_libraries::SharedLibrariesKey, KlibLibrariesOpenError> {
        let records = self
            .records
            .iter()
            .map(record_key)
            .collect::<Result<_, KlibLibrariesOpenError>>()?;
        Ok(super::shared_libraries::SharedLibrariesKey {
            records,
            platform_module: self.platform_module.clone(),
            signature_link: self.signature_link,
        })
    }

    fn build_shared_parts(&self) -> Result<super::SharedKlibParts, KlibLibrariesOpenError> {
        let Self {
            records,
            platform_module,
            input_modules: _,
            signature_link,
        } = self;
        let signature_link = *signature_link;
        // Each archive's fragments are signed once per generation and role and shared by every
        // input set that includes it; this input set only merges them. A module a later archive
        // repeats is signed against what the earlier ones published, as one inventory would, and
        // so is not shared.
        let mut published_by_module: crate::fx_hash::HashMap<
            &str,
            super::inventory::DeclaredSignatures,
        > = crate::fx_hash::HashMap::default();
        let mut signed_archives = Vec::with_capacity(records.len());
        for record in records {
            let signed = match published_by_module.get_mut(record.module.as_str()) {
                Some(published) => std::sync::Arc::new(sign_archive(record, published.clone())?),
                None => super::shared_signed::SharedSignedArchives::process().get_or_sign(
                    record_key(record)?,
                    super::resident_budget::retained_bytes(record.archive.semantic_bytes()),
                    || sign_archive(record, Default::default()),
                )?,
            };
            published_by_module
                .entry(record.module.as_str())
                .or_default()
                .extend(signed.declared.iter().cloned());
            signed_archives.push(signed);
        }
        let stock_only = stock_only_declarations(records)?;
        let mut inventory = PackageInventory::from_signed_packages(
            signed_archives.iter().flat_map(|archive| &archive.packages),
        );
        // Only a declaration metadata marks as defaulted has a default to read from the IR.
        let wanted = inventory.default_selection();
        let inline_wanted = inventory.inline_body_selection();
        let mut defaults = ParameterDefaults::default();
        let mut body_libraries = Vec::new();
        let mut inline_body_libraries = Vec::new();
        let mut body_provider_snapshots = Vec::new();
        for record in records {
            let library = &record.input.path;
            let body_provider = body_provider_snapshot(record)?;
            let manifest = record
                .archive
                .manifest()
                .map_err(KlibLibrariesOpenError::Archive)?;
            // A metadata KLIB (`-Xmetadata-klib`) deliberately carries linkdata without an IR
            // channel. Its declaration-level default flags remain useful, but it publishes no
            // constant realization to attach. Once any IR entry exists, keep treating the channel
            // as an all-or-nothing serialized format so a partial/corrupt library is rejected.
            if record.archive.ir_entries().is_empty() {
                // A metadata-only archive still owns its producer-declared dependency edges. Keep
                // an empty graph node so body lookup can traverse through it to a reachable
                // body-carrying provider without treating this archive itself as one.
                let body_library = KlibBodyLibrary::from_manifest(
                    &manifest,
                    crate::metadata::klib_ir::KlibIrModuleTrees::default(),
                )
                .ok_or_else(|| KlibLibrariesOpenError::MissingUniqueName {
                    library: library.to_path_buf(),
                })?;
                // An interop library serializes no IR at all: a body calls its C functions by the
                // signatures its metadata declares them under.
                let body_library = if record.native_interop_library {
                    body_library.declaring_metadata_functions(
                        inventory
                            .direct_c_function_signatures(&record.module)
                            .cloned()
                            .map(KlibIrSignature::Public)
                            .chain(
                                inventory
                                    .struct_member_accessor_signatures(&record.module)
                                    .map(KlibIrSignature::Accessor),
                            ),
                    )
                } else {
                    body_library
                };
                body_libraries.push(body_library);
                let inline_library = KlibBodyLibrary::from_manifest(
                    &manifest,
                    crate::metadata::klib_ir::KlibIrModuleTrees::default(),
                )
                .ok_or_else(|| KlibLibrariesOpenError::MissingUniqueName {
                    library: library.to_path_buf(),
                })?;
                inline_body_libraries.push(inline_library);
                body_provider_snapshots.push((record.module.clone(), body_provider));
                continue;
            }
            // Ordinary IR remains authoritative for defaults, intrinsic bodies and general body
            // queries. Prepared-inline IR is decoded independently below: its declaration copies
            // are not allowed to masquerade as the module's complete ordinary IR.
            let main_trees = if record.archive.has_main_ir() {
                Some(
                    super::shared_trees::SharedTrees::process()
                        .main_declaration_trees(&record.archive)
                        .map_err(|error| shared_trees_error(library, error))?,
                )
            } else {
                None
            };
            if let Some(trees) = main_trees {
                inventory.attach_ir_intrinsics(&record.module, record.intrinsic_platform, &trees);
                defaults.add_library(
                    &record.module,
                    &trees,
                    &wanted,
                    record.compiler_builtin_owner,
                );
                let body_library = KlibBodyLibrary::from_manifest_shared(&manifest, trees)
                    .ok_or_else(|| KlibLibrariesOpenError::MissingUniqueName {
                        library: library.to_path_buf(),
                    })?;
                body_libraries.push(body_library);
            } else {
                let body_library = KlibBodyLibrary::from_manifest(
                    &manifest,
                    crate::metadata::klib_ir::KlibIrModuleTrees::default(),
                )
                .ok_or_else(|| KlibLibrariesOpenError::MissingUniqueName {
                    library: library.to_path_buf(),
                })?;
                body_libraries.push(body_library);
            }

            // Kotlin's prepared component exclusively owns cross-module inline copies. Ordinary
            // IR remains the complete module body/default channel above; absence of a prepared
            // component means this library publishes no cross-module inline plan.
            let inline_trees = if record.archive.has_inlinable_ir() {
                super::shared_trees::SharedTrees::process()
                    .inline_declaration_trees(
                        &record.archive,
                        inline_wanted.of_module(&record.module),
                    )
                    .map_err(|error| shared_trees_error(library, error))?
            } else {
                std::sync::Arc::default()
            };
            let inline_library = KlibBodyLibrary::from_manifest_shared(&manifest, inline_trees)
                .ok_or_else(|| KlibLibrariesOpenError::MissingUniqueName {
                    library: library.to_path_buf(),
                })?;
            inline_body_libraries.push(inline_library);
            body_provider_snapshots.push((record.module.clone(), body_provider));
        }
        inventory.attach_defaults(&defaults);
        let (body_libraries, inline_body_libraries) = match &platform_module {
            Some(platform) => (
                body_libraries
                    .into_iter()
                    .map(|library| library.depending_on_platform(platform))
                    .collect(),
                inline_body_libraries
                    .into_iter()
                    .map(|library| library.depending_on_platform(platform))
                    .collect(),
            ),
            None => (body_libraries, inline_body_libraries),
        };
        let bodies = KlibDeclarationBodies::from_body_libraries(body_libraries)
            .map_err(KlibLibrariesOpenError::Bodies)?
            .linked_by(signature_link)
            .with_stock_only(stock_only);
        // The prepared-inline copies come from the same libraries in the same order, so a call
        // inside one links to the declaration the ordinary bodies link it to.
        let inline_bodies = KlibDeclarationBodies::from_body_libraries(inline_body_libraries)
            .map_err(KlibLibrariesOpenError::Bodies)?
            .linked_by(signature_link);
        let body_snapshot = platform_module.as_ref().map(|platform_module| {
            if signature_link.uses_whole_program_owners() {
                return crate::libraries::DependencyBodySnapshot::for_whole_program(
                    body_provider_snapshots
                        .into_iter()
                        .map(|(_, snapshot)| snapshot)
                        .collect(),
                    signature_link,
                );
            }
            let reachable = bodies.body_provider_modules(platform_module);
            crate::libraries::DependencyBodySnapshot::new(
                body_provider_snapshots
                    .into_iter()
                    .filter_map(|(module, snapshot)| {
                        reachable.contains(&module).then_some(snapshot)
                    })
                    .collect(),
            )
        });
        Ok(KlibLibraries::over_with_bodies_and_snapshot(
            std::sync::Arc::new(inventory),
            bodies,
            std::sync::Arc::new(inline_bodies),
            body_snapshot,
        )
        .into_shared())
    }
}

/// The declarations each replacement platform library records that only the library it replaces
/// declares, by its module.
fn stock_only_declarations(
    records: &[LibraryRecord<'_>],
) -> Result<
    Vec<(
        String,
        crate::fx_hash::HashSet<crate::metadata::id_signature::KlibPublicIdSignature>,
    )>,
    KlibLibrariesOpenError,
> {
    let entry = crate::klib::STOCK_ONLY_SIGNATURES_ENTRY;
    let mut declarations = Vec::new();
    for record in records {
        if record
            .archive
            .entries()
            .binary_search_by(|known| known.as_str().cmp(entry))
            .is_err()
        {
            continue;
        }
        let library = record.input.path.clone();
        let refused = |detail: String| KlibLibrariesOpenError::StockOnlySignatures {
            library: library.clone(),
            detail,
        };
        let bytes = record
            .archive
            .read(entry)
            .map_err(KlibLibrariesOpenError::Archive)?;
        let text =
            std::str::from_utf8(&bytes).map_err(|_| refused(format!("{entry} is not UTF-8")))?;
        let signatures = super::declaration_bodies::parse_stock_only(text).map_err(refused)?;
        declarations.push((record.module.clone(), signatures));
    }
    Ok(declarations)
}

fn shared_trees_error(
    library: &Path,
    error: super::shared_trees::SharedTreesError,
) -> KlibLibrariesOpenError {
    match error {
        super::shared_trees::SharedTreesError::Fingerprint(error) => {
            KlibLibrariesOpenError::Archive(error)
        }
        super::shared_trees::SharedTreesError::Decode(error) => {
            KlibLibrariesOpenError::Declarations {
                library: library.to_path_buf(),
                error,
            }
        }
    }
}

fn validate_current_generation(record: &LibraryRecord<'_>) -> Result<(), KlibLibrariesOpenError> {
    if record.input.archive_bytes.is_none()
        && !opened_generation_is_current(&record.input.path, &record.archive)?
    {
        return Err(KlibLibrariesOpenError::ChangedDuringOpen {
            library: record.input.path.clone(),
        });
    }
    Ok(())
}

/// Compare the immutable generation an open decoded with a fresh census and snapshot of the path.
/// Kept as one operation so the publication guard and its mutation regression exercise the same
/// authority check.
pub(super) fn opened_generation_is_current(
    library: &Path,
    opened: &KlibArchive,
) -> Result<bool, KlibLibrariesOpenError> {
    let current = opened
        .reopen_selected(library)
        .map_err(KlibLibrariesOpenError::Archive)?;
    let opened_fingerprint = opened
        .content_fingerprint()
        .map_err(KlibLibrariesOpenError::Archive)?;
    let current_fingerprint = current
        .content_fingerprint()
        .map_err(KlibLibrariesOpenError::Archive)?;
    Ok(opened_fingerprint == current_fingerprint)
}

/// Snapshot one active body provider. Inactive same-module records never reach this channel.
fn body_provider_snapshot(
    record: &LibraryRecord<'_>,
) -> Result<crate::libraries::DependencyBodyProviderSnapshot, KlibLibrariesOpenError> {
    let location = if record.input.archive_bytes.is_some() {
        record.input.path.clone()
    } else {
        std::fs::canonicalize(&record.input.path).map_err(|source| {
            KlibLibrariesOpenError::Archive(KlibError::Io {
                operation: "canonicalize",
                path: record.input.path.clone(),
                source,
            })
        })?
    };
    let content_fingerprint = record
        .archive
        .content_fingerprint()
        .map_err(KlibLibrariesOpenError::Archive)?;
    let manifest = record
        .archive
        .manifest()
        .map_err(KlibLibrariesOpenError::Archive)?;
    Ok(crate::libraries::DependencyBodyProviderSnapshot::new(
        location,
        &record.module,
        manifest.abi_version(),
        manifest.compiler_version(),
        manifest.metadata_version(),
        content_fingerprint,
        record.input.role.snapshot_role(),
    ))
}

impl KlibStdlibSemantics {
    const fn intrinsic_platform(self) -> Option<super::target_intrinsics::TargetIntrinsicPlatform> {
        match self {
            Self::Native => Some(super::target_intrinsics::TargetIntrinsicPlatform::Native),
            Self::Wasm => Some(super::target_intrinsics::TargetIntrinsicPlatform::Wasm),
            Self::Plain => None,
        }
    }
}

/// What one archive contributes to a shared build, with the exact generation and role it was
/// built from.
fn record_key(
    record: &LibraryRecord<'_>,
) -> Result<super::shared_libraries::RecordKey, KlibLibrariesOpenError> {
    Ok(super::shared_libraries::RecordKey {
        provider: body_provider_snapshot(record)?,
        module: record.module.clone(),
        compiler_builtin_owner: record.compiler_builtin_owner,
        internal_friend: record.internal_friend,
        intrinsic_platform: record.intrinsic_platform,
        native_interop_library: record.native_interop_library,
    })
}

/// Decode and sign the package fragments of `record`, skipping what `declared` already holds.
fn sign_archive(
    record: &LibraryRecord<'_>,
    mut declared: super::inventory::DeclaredSignatures,
) -> Result<super::shared_signed::SignedArchive, KlibLibrariesOpenError> {
    let packages = package_fragments(
        &record.input.path,
        &record.archive,
        record.compiler_builtin_owner,
        record.internal_friend,
        &record.module,
        record.intrinsic_platform,
        record.native_interop_library,
    )?;
    let packages = super::inventory::sign_packages(packages, &mut declared)
        .map_err(KlibLibrariesOpenError::Declaration)?;
    Ok(super::shared_signed::SignedArchive { packages, declared })
}

fn package_fragments(
    library: &Path,
    archive: &KlibArchive,
    compiler_builtin_owner: bool,
    internal_friend: bool,
    module: &str,
    intrinsic_platform: Option<super::target_intrinsics::TargetIntrinsicPlatform>,
    native_interop_library: bool,
) -> Result<Vec<ArchivePackageInput>, KlibLibrariesOpenError> {
    // The serialized IR says which signature a call to each function links to, which a compiler
    // plugin's appended parameters change from the one its metadata mangles to.
    let compiled = if archive.has_main_ir() {
        let trees = super::shared_trees::SharedTrees::process()
            .main_declaration_trees(archive)
            .map_err(|error| shared_trees_error(library, error))?;
        CompiledEntries::of(trees)
    } else {
        CompiledEntries::default()
    };
    archive
        .package_fragments()
        .into_iter()
        .map(|fragment| {
            let bytes = archive
                .read(&fragment.entry)
                .map_err(KlibLibrariesOpenError::Archive)?;
            let package = parse_package_fragment_checked(&bytes).map_err(|error| {
                KlibLibrariesOpenError::Fragment {
                    library: library.to_path_buf(),
                    entry: fragment.entry.clone(),
                    error,
                }
            })?;
            let segments = if fragment.package_fqname.is_empty() {
                Vec::new()
            } else {
                fragment
                    .package_fqname
                    .split('.')
                    .map(str::to_owned)
                    .collect()
            };
            Ok(ArchivePackageInput {
                segments,
                package,
                compiler_builtin_owner,
                internal_friend,
                module: Some(module.to_owned()),
                intrinsic_platform,
                native_interop_library,
                compiled: compiled.clone(),
            })
        })
        .collect()
}
