//! The platform libraries krusty makes, and where it finds them.
//!
//! Each is a packed KLIB made from readable sources by `scripts/platform-libraries.sh` (`krusty
//! cinterop` over the Kotlin/Native distribution's own `.def` files); none is checked in. They sit
//! in a directory laid out as `<release>/<target>/<module>.klib`, keyed by the exact Kotlin release
//! whose stock library each stands in for and by the Kotlin/Native target. A release archive
//! carries that directory beside the executable; a checkout makes it with `just platform-libraries`.
//! This module is only the finder: how the files reach a compilation.
//!
//! A release and target krusty makes libraries for, whose directory cannot be found, is an error
//! naming where it looked. It is never read as the stock library instead.

use super::PlatformLibrariesError;
use crate::NativeTarget;
use krusty::kotlin_version::KotlinVersion;
use std::path::{Path, PathBuf};

/// The directory that holds the libraries, overriding every other place.
const DIRECTORY_VARIABLE: &str = "KRUSTY_PLATFORM_LIBRARIES";

/// The releases and Kotlin/Native targets `scripts/platform-libraries.sh` makes libraries for; a
/// pair not listed here reads the stock library as given.
const MADE_FOR: &[(&str, &str)] = &[("2.4.21", "linux_x64"), ("2.5.0", "linux_x64")];

/// Paths of the libraries made for `release` on `target`, if krusty makes any.
pub(super) fn materialized(
    release: KotlinVersion,
    target: NativeTarget,
) -> Result<Vec<PathBuf>, PlatformLibrariesError> {
    let release = release.to_string();
    let Some(konan_target) = target.konan_name() else {
        return Ok(Vec::new());
    };
    if !MADE_FOR.contains(&(release.as_str(), konan_target)) {
        return Ok(Vec::new());
    }
    let variable = std::env::var_os(DIRECTORY_VARIABLE).filter(|value| !value.is_empty());
    let roots = match variable {
        Some(directory) => vec![PathBuf::from(directory)],
        None => default_roots(),
    };
    libraries_in(&roots, &release, konan_target)
}

/// The places a made library directory is looked for when the variable names none: beside the
/// executable (a release archive; also a test binary's profile directory), then the checkout's
/// `target/cache/platform-libraries`.
fn default_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(directory) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        roots.extend(
            directory
                .ancestors()
                .take(2)
                .map(|ancestor| ancestor.join("platform-libraries")),
        );
    }
    roots.extend(krusty::toolchain::provisioned_platform_libraries());
    roots
}

/// The file beside a release's libraries that records what made them.
const GENERATOR_FILE: &str = ".generator";

/// Refuses the libraries of `directory` (`<root>/<release>/<target>`) unless they were made by the
/// generator this krusty carries: libraries kept from an older krusty can lack what a link needs
/// now, and that surfaces far from its cause as an unrelated undefined symbol.
fn check_generator(directory: &Path, release: &str) -> Result<(), PlatformLibrariesError> {
    let recorded = directory
        .parent()
        .map(|release_directory| release_directory.join(GENERATOR_FILE))
        .and_then(|file| std::fs::read_to_string(file).ok());
    let recorded = recorded.as_deref().map(str::trim);
    if recorded == Some(super::GENERATOR) {
        return Ok(());
    }
    Err(PlatformLibrariesError::Unreadable(format!(
        "krusty's platform libraries for Kotlin {release} in {} were made by a different krusty \
         (generator {}, this krusty's is {}); run `just platform-libraries {release}` in a \
         checkout to make them again",
        directory.display(),
        recorded.unwrap_or("not recorded"),
        super::GENERATOR
    )))
}

/// The `.klib` files of the first of `roots` that holds `<release>/<target>`, sorted by name.
fn libraries_in(
    roots: &[PathBuf],
    release: &str,
    target: &str,
) -> Result<Vec<PathBuf>, PlatformLibrariesError> {
    let Some(directory) = roots
        .iter()
        .map(|root| root.join(release).join(target))
        .find(|directory| directory.is_dir())
    else {
        let searched = roots
            .iter()
            .map(|root| root.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        return Err(PlatformLibrariesError::Unreadable(format!(
            "krusty's platform libraries for Kotlin {release} on {target} are not made: looked in \
             [{searched}]; run `just platform-libraries {release}` in a checkout, or set \
             {DIRECTORY_VARIABLE} to a directory laid out as <release>/<target>/<module>.klib"
        )));
    };
    let unreadable = |error: std::io::Error| {
        PlatformLibrariesError::Unreadable(format!(
            "cannot read krusty's platform libraries in {}: {error}",
            directory.display()
        ))
    };
    check_generator(&directory, release)?;
    let mut libraries = Vec::new();
    for entry in std::fs::read_dir(&directory).map_err(unreadable)? {
        let path = entry.map_err(unreadable)?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "klib")
        {
            libraries.push(path);
        }
    }
    if libraries.is_empty() {
        return Err(PlatformLibrariesError::Unreadable(format!(
            "krusty's platform library directory {} holds no .klib",
            directory.display()
        )));
    }
    libraries.sort();
    Ok(libraries)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!(
            "krusty-platform-libraries-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).expect("create the scratch directory");
        directory
    }

    /// Records that `release`'s libraries below `root` were made by this krusty's generator.
    fn stamp(root: &Path, release: &str) {
        std::fs::create_dir_all(root.join(release)).expect("create the release directory");
        std::fs::write(
            root.join(release).join(GENERATOR_FILE),
            format!("{}\n", super::super::GENERATOR),
        )
        .expect("record the generator");
    }

    #[test]
    fn the_libraries_of_the_exact_release_and_target_are_listed_by_name() {
        let root = scratch("listed");
        stamp(&root, "2.4.21");
        let wanted = root.join("2.4.21").join("linux_x64");
        std::fs::create_dir_all(&wanted).expect("create the directory");
        std::fs::create_dir_all(root.join("2.5.0").join("linux_x64")).expect("another release");
        std::fs::write(wanted.join("b.klib"), b"b").expect("write b");
        std::fs::write(wanted.join("a.klib"), b"a").expect("write a");
        std::fs::write(wanted.join("notes.txt"), b"x").expect("write a stray file");
        assert_eq!(
            libraries_in(std::slice::from_ref(&root), "2.4.21", "linux_x64")
                .expect("find the libraries"),
            vec![wanted.join("a.klib"), wanted.join("b.klib")]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_directory_that_is_not_made_is_an_error_naming_where_it_looked() {
        let root = scratch("missing");
        let error = libraries_in(std::slice::from_ref(&root), "2.4.21", "linux_x64")
            .expect_err("nothing is made here");
        let message = error.to_string();
        assert!(
            message.contains("are not made")
                && message.contains(&root.display().to_string())
                && message.contains("just platform-libraries 2.4.21"),
            "{message}"
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_directory_without_a_klib_is_an_error() {
        let root = scratch("empty");
        stamp(&root, "2.4.21");
        std::fs::create_dir_all(root.join("2.4.21").join("linux_x64")).expect("create");
        let error = libraries_in(std::slice::from_ref(&root), "2.4.21", "linux_x64")
            .expect_err("no library");
        assert!(error.to_string().contains("holds no .klib"), "{error}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn libraries_made_by_another_generator_are_refused_with_the_command_that_makes_them() {
        let root = scratch("foreign");
        let directory = root.join("2.4.21").join("linux_x64");
        std::fs::create_dir_all(&directory).expect("create the directory");
        std::fs::write(directory.join("a.klib"), b"a").expect("write a library");
        std::fs::write(
            root.join("2.4.21").join(GENERATOR_FILE),
            "0123456789abcdef\n",
        )
        .expect("record another generator");
        let error = libraries_in(std::slice::from_ref(&root), "2.4.21", "linux_x64")
            .expect_err("another generator made these");
        assert_eq!(
            error.to_string(),
            format!(
                "krusty's platform libraries for Kotlin 2.4.21 in {} were made by a different \
                 krusty (generator 0123456789abcdef, this krusty's is {}); run `just \
                 platform-libraries 2.4.21` in a checkout to make them again",
                directory.display(),
                super::super::GENERATOR
            )
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn libraries_that_record_no_generator_are_refused() {
        let root = scratch("unrecorded");
        let directory = root.join("2.4.21").join("linux_x64");
        std::fs::create_dir_all(&directory).expect("create the directory");
        std::fs::write(directory.join("a.klib"), b"a").expect("write a library");
        let error = libraries_in(std::slice::from_ref(&root), "2.4.21", "linux_x64")
            .expect_err("nothing records the generator");
        assert_eq!(
            error.to_string(),
            format!(
                "krusty's platform libraries for Kotlin 2.4.21 in {} were made by a different \
                 krusty (generator not recorded, this krusty's is {}); run `just \
                 platform-libraries 2.4.21` in a checkout to make them again",
                directory.display(),
                super::super::GENERATOR
            )
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}
