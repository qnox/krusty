//! krusty's own Kotlin/Native platform libraries, used wherever a program names the stock one.
//!
//! Kotlin/Native's platform libraries (`platform.posix` and the rest) are bridge-mode interop
//! libraries: their bodies call C through stubs Kotlin/Native compiles from bitcode, which krusty
//! does not consume. krusty carries its own direct-mode build of each one, made by `krusty
//! cinterop` from the same `.def` file. A selected KLIB input whose manifest names one of these
//! modules is read from krusty's build instead, keeping its role, and only when the two manifests
//! agree on every field the `.def` file and the producing release fix ([`identity`]); a
//! disagreement is a refusal naming the field. An input krusty has no build of is read as given.
//!
//! The declarations only the stock library makes (a C declaration krusty's header parse does not
//! surface) are recorded inside krusty's build, so a library body that calls one is declined by
//! name rather than as an unknown callee.

mod identity;
mod prebuilt;

pub use identity::PlatformLibraryMismatch;

/// What makes the platform libraries this krusty reads: a digest of the interop library generator
/// and the script that drives it, computed when krusty is built. `just platform-libraries` records
/// it beside the libraries it makes, and a reader refuses libraries recorded with another value.
pub const GENERATOR: &str = env!("KRUSTY_PLATFORM_GENERATOR");

use krusty::klib::KlibArchive;
use std::path::{Path, PathBuf};

/// The platform libraries krusty substitutes for Kotlin/Native's, by manifest module name.
#[derive(Clone, Debug, Default)]
pub struct PlatformLibraries {
    replacements: Vec<(String, PathBuf)>,
}

impl PlatformLibraries {
    /// No substitution: every input is read as given.
    pub fn none() -> Self {
        Self::default()
    }

    /// The platform libraries at `paths`, each standing in for the stock library its manifest's
    /// `unique_name` names.
    pub fn from_paths(
        paths: impl IntoIterator<Item = PathBuf>,
    ) -> Result<Self, PlatformLibrariesError> {
        let mut replacements: Vec<(String, PathBuf)> = Vec::new();
        for path in paths {
            let archive = KlibArchive::open(&path)
                .and_then(|archive| archive.manifest())
                .map_err(|error| PlatformLibrariesError::Unreadable(error.to_string()))?;
            let module = archive.unique_name().map(str::to_owned).ok_or_else(|| {
                PlatformLibrariesError::Unreadable(format!(
                    "the platform library {} has no manifest unique_name",
                    path.display()
                ))
            })?;
            if let Some((_, first)) = replacements.iter().find(|(name, _)| *name == module) {
                return Err(PlatformLibrariesError::Unreadable(format!(
                    "the platform libraries {} and {} are both `{module}`",
                    first.display(),
                    path.display()
                )));
            }
            replacements.push((module, path));
        }
        Ok(Self { replacements })
    }

    /// The platform libraries krusty carries for Kotlin `release` on `target`, written out where
    /// the KLIB reader can open them.
    pub fn prebuilt(
        release: krusty::kotlin_version::KotlinVersion,
        target: crate::NativeTarget,
    ) -> Result<Self, PlatformLibrariesError> {
        Self::from_paths(prebuilt::materialized(release, target)?)
    }

    /// krusty's library for the stock module `module`, if it has one: the made `.klib` the
    /// compilation reads, which a test that needs its path asks for here.
    pub fn replacement(&self, module: &str) -> Option<&Path> {
        self.replacements
            .iter()
            .find(|(name, _)| name == module)
            .map(|(_, path)| path.as_path())
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.replacements.is_empty()
    }
}

/// Why krusty's platform libraries could not be selected.
#[derive(Debug)]
pub enum PlatformLibrariesError {
    /// A platform library could not be written out or read as a KLIB with a module name.
    Unreadable(String),
}

impl std::fmt::Display for PlatformLibrariesError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unreadable(detail) => formatter.write_str(detail),
        }
    }
}

impl std::error::Error for PlatformLibrariesError {}

pub(crate) use identity::mismatch;
