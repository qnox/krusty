//! One archive's fragments of one package, decoded and loaded the first time something needs the
//! package.
//!
//! Opening an archive only lists its package fragments. Decoding a fragment and loading its
//! declarations reads that fragment, the authority its archive was given, and the signatures that
//! earlier fragments of the same archive in the same package; no other package takes part,
//! because every signature names its declaring package. Two archives of one module never reach
//! publication (the body index rejects them), so the loading of a package from an archive
//! generation and role is shared by every input set that includes the archive.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use super::super::archives::KlibLibrariesOpenError;
use super::super::target_intrinsics::TargetIntrinsicPlatform;
use crate::klib::KlibArchive;
use crate::metadata::semantic::parse_package_fragment_checked;

use super::loaded_packages::{load_packages, package_identity, DeclaredSignatures, LoadedPackage};
use super::ArchivePackageInput;
use crate::types::TypeName;

/// The role an input assembly gave an archive, which shapes how its declarations are loaded.
#[derive(Clone)]
pub(in super::super) struct ArchiveRole {
    pub(in super::super) library: PathBuf,
    pub(in super::super) module: String,
    pub(in super::super) compiler_builtin_owner: bool,
    pub(in super::super) internal_friend: bool,
    pub(in super::super) intrinsic_platform: Option<TargetIntrinsicPlatform>,
    pub(in super::super) native_interop_library: bool,
}

/// The fragments of one package that one archive serializes, with their loading once it has been
/// needed. A failure is kept as the message it is reported with.
pub(in super::super) struct ArchivePackage {
    archive: Arc<KlibArchive>,
    role: ArchiveRole,
    segments: Vec<String>,
    entries: Vec<String>,
    loaded: OnceLock<Result<Arc<LoadedArchivePackage>, Arc<str>>>,
}

/// An archive's fragments of one package, loaded.
pub(in super::super) struct LoadedArchivePackage {
    pub(super) packages: Vec<LoadedPackage>,
}

impl ArchivePackage {
    pub(super) fn identity(&self) -> TypeName {
        package_identity(&self.segments)
    }

    pub(super) fn segments(&self) -> &[String] {
        &self.segments
    }

    pub(super) fn intrinsic_platform(&self) -> Option<TargetIntrinsicPlatform> {
        self.role.intrinsic_platform
    }

    /// The fragments loaded, once per archive generation and role however many input sets
    /// include the archive.
    pub(super) fn loaded(&self) -> Result<Arc<LoadedArchivePackage>, Arc<str>> {
        self.loaded
            .get_or_init(|| {
                self.try_sign()
                    .map(Arc::new)
                    .map_err(|error| Arc::from(error.to_string()))
            })
            .clone()
    }

    fn try_sign(&self) -> Result<LoadedArchivePackage, KlibLibrariesOpenError> {
        let role = &self.role;
        let mut declared = DeclaredSignatures::default();
        let mut inputs = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let bytes = self
                .archive
                .read(entry)
                .map_err(KlibLibrariesOpenError::Archive)?;
            let package = parse_package_fragment_checked(&bytes).map_err(|error| {
                KlibLibrariesOpenError::Fragment {
                    library: role.library.clone(),
                    entry: entry.clone(),
                    error,
                }
            })?;
            inputs.push(ArchivePackageInput {
                segments: self.segments.clone(),
                package,
                compiler_builtin_owner: role.compiler_builtin_owner,
                internal_friend: role.internal_friend,
                module: Some(role.module.clone()),
                intrinsic_platform: role.intrinsic_platform,
                native_interop_library: role.native_interop_library,
            });
        }
        let packages =
            load_packages(inputs, &mut declared).map_err(KlibLibrariesOpenError::Declaration)?;
        Ok(LoadedArchivePackage { packages })
    }
}

/// The packages one archive serializes, in the order their fragments merge.
pub(in super::super) struct ArchiveIndex {
    pub(super) packages: Vec<Arc<ArchivePackage>>,
}

impl ArchiveIndex {
    /// List the package fragments of `archive` without decoding any of them.
    pub(in super::super) fn of(archive: &Arc<KlibArchive>, role: &ArchiveRole) -> Self {
        let mut packages: Vec<(String, Vec<String>)> = Vec::new();
        for fragment in archive.package_fragments() {
            match packages.last_mut() {
                Some((fqname, entries)) if *fqname == fragment.package_fqname => {
                    entries.push(fragment.entry);
                }
                _ => packages.push((fragment.package_fqname, vec![fragment.entry])),
            }
        }
        Self {
            packages: packages
                .into_iter()
                .map(|(fqname, entries)| {
                    let segments = if fqname.is_empty() {
                        Vec::new()
                    } else {
                        fqname.split('.').map(str::to_owned).collect()
                    };
                    Arc::new(ArchivePackage {
                        archive: Arc::clone(archive),
                        role: role.clone(),
                        segments,
                        entries,
                        loaded: OnceLock::new(),
                    })
                })
                .collect(),
        }
    }

    /// The failure each package of this index has recorded so far, without loading any.
    #[cfg(test)]
    pub(in super::super) fn recorded_failures(&self) -> Vec<Option<Arc<str>>> {
        self.packages
            .iter()
            .map(|package| {
                package
                    .loaded
                    .get()
                    .and_then(|loaded| loaded.as_ref().err().cloned())
            })
            .collect()
    }

    /// An index of no packages.
    #[cfg(test)]
    pub(in super::super) fn empty() -> Self {
        Self {
            packages: Vec::new(),
        }
    }
}
