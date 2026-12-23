//! The platform libraries carried inside krusty, and where they are written out to be read.
//!
//! Each is a packed KLIB, checked in under `crates/krusty-native/platform/` and embedded in the
//! binary, keyed by the exact Kotlin release whose stock library it stands in for and by the
//! Kotlin/Native target. `just platform-libraries` regenerates them and CI checks the checked-in
//! bytes are what it produces. This module is only the carrier: how the bytes reach a compilation.
//!
//! The KLIB reader opens a path, so a library is written once to krusty's cache directory under a
//! name made from its content, and rewritten whenever what is there is not those bytes.

use super::PlatformLibrariesError;
use crate::NativeTarget;
use krusty::kotlin_version::KotlinVersion;
use std::path::{Path, PathBuf};

/// One carried library: the Kotlin release and Kotlin/Native target it is for, and its bytes.
type CarriedLibrary = (&'static str, &'static str, &'static [u8]);

/// Every platform library krusty carries; a library not listed here is read as the stock one.
const CARRIED: &[CarriedLibrary] = &[
    (
        "2.4.21",
        "linux_x64",
        include_bytes!(
            "../../platform/2.4.21/linux_x64/org.jetbrains.kotlin.native.platform.iconv.klib"
        ),
    ),
    (
        "2.4.21",
        "linux_x64",
        include_bytes!(
            "../../platform/2.4.21/linux_x64/org.jetbrains.kotlin.native.platform.posix.klib"
        ),
    ),
    (
        "2.5.0",
        "linux_x64",
        include_bytes!(
            "../../platform/2.5.0/linux_x64/org.jetbrains.kotlin.native.platform.iconv.klib"
        ),
    ),
    (
        "2.5.0",
        "linux_x64",
        include_bytes!(
            "../../platform/2.5.0/linux_x64/org.jetbrains.kotlin.native.platform.posix.klib"
        ),
    ),
];

/// Paths of the libraries carried for `release` on `target`, written out under krusty's cache.
pub(super) fn materialized(
    release: KotlinVersion,
    target: NativeTarget,
) -> Result<Vec<PathBuf>, PlatformLibrariesError> {
    let libraries = carried(CARRIED, release, target);
    if libraries.is_empty() {
        return Ok(Vec::new());
    }
    let directory = cache_directory().ok_or_else(|| {
        PlatformLibrariesError::Unreadable(
            "krusty's platform libraries need a cache directory: set XDG_CACHE_HOME or HOME"
                .to_owned(),
        )
    })?;
    libraries
        .into_iter()
        .map(|bytes| write_out(&directory, bytes))
        .collect()
}

/// The bytes in `table` carried for exactly `release` and `target`.
fn carried(
    table: &[CarriedLibrary],
    release: KotlinVersion,
    target: NativeTarget,
) -> Vec<&'static [u8]> {
    let release = release.to_string();
    let Some(konan_target) = target.konan_name() else {
        return Vec::new();
    };
    table
        .iter()
        .filter(|(for_release, for_target, _)| {
            *for_release == release && *for_target == konan_target
        })
        .map(|(_, _, bytes)| *bytes)
        .collect()
}

fn cache_directory() -> Option<PathBuf> {
    let variable = |name| std::env::var_os(name).filter(|value| !value.is_empty());
    let root = variable("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| variable("HOME").map(|home| PathBuf::from(home).join(".cache")))?;
    Some(root.join("krusty").join("platform-libraries"))
}

/// `bytes` as the file `<digest>.klib` in `directory`, written there unless it already holds
/// exactly these bytes. The file is replaced whole, never rewritten in place, so a concurrent
/// reader sees one complete library.
fn write_out(directory: &Path, bytes: &[u8]) -> Result<PathBuf, PlatformLibrariesError> {
    let unwritable = |error: std::io::Error, path: &Path| {
        PlatformLibrariesError::Unreadable(format!(
            "cannot write krusty's platform library to {}: {error}",
            path.display()
        ))
    };
    let path = directory.join(format!("{:016x}.klib", content_name(bytes)));
    if std::fs::read(&path).is_ok_and(|present| present == bytes) {
        return Ok(path);
    }
    std::fs::create_dir_all(directory).map_err(|error| unwritable(error, directory))?;
    // Threads of one process write the same library concurrently, so each stages its own file.
    static STAGED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let staging = directory.join(format!(
        ".{}.{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default(),
        std::process::id(),
        STAGED.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&staging, bytes).map_err(|error| unwritable(error, &staging))?;
    std::fs::rename(&staging, &path).map_err(|error| {
        let _ = std::fs::remove_file(&staging);
        unwritable(error, &path)
    })?;
    Ok(path)
}

/// FNV-1a over `bytes`: a file name that differs between two krusty builds carrying different
/// bytes, so neither rewrites the other's library. The bytes themselves are what is checked.
fn content_name(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Arch, Os};

    const LINUX_X64: NativeTarget = NativeTarget {
        arch: Arch::X86_64,
        os: Os::Linux,
    };

    #[test]
    fn a_library_is_carried_for_its_exact_release_and_target_only() {
        let table: &[CarriedLibrary] = &[
            ("2.4.21", "linux_x64", b"posix 2.4.21"),
            ("2.4.20", "linux_x64", b"posix 2.4.20"),
            ("2.4.21", "linux_arm64", b"posix arm64"),
        ];
        assert_eq!(
            carried(table, KotlinVersion::V2_4_21, LINUX_X64),
            vec![b"posix 2.4.21".as_slice()]
        );
        assert_eq!(
            carried(table, KotlinVersion::V2_5_0, LINUX_X64),
            Vec::<&[u8]>::new()
        );
    }

    #[test]
    fn a_library_is_written_once_and_rewritten_when_its_file_changed() {
        let directory =
            std::env::temp_dir().join(format!("krusty-platform-libraries-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        let path = write_out(&directory, b"library bytes").expect("write the library");
        assert_eq!(
            std::fs::read(&path).expect("read it back"),
            b"library bytes"
        );
        assert_eq!(
            write_out(&directory, b"library bytes").expect("find the library"),
            path
        );
        std::fs::write(&path, b"tampered").expect("change the written library");
        assert_eq!(
            write_out(&directory, b"library bytes").expect("rewrite the library"),
            path
        );
        assert_eq!(
            std::fs::read(&path).expect("read it back"),
            b"library bytes"
        );
        assert_eq!(
            std::fs::read_dir(&directory)
                .expect("list the cache")
                .count(),
            1,
            "no staging file is left behind"
        );
        let _ = std::fs::remove_dir_all(&directory);
    }
}
